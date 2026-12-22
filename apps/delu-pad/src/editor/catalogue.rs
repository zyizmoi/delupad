//! 文档目录: the heading outline at the top left of the page, and the page
//! margins that make room for it.

use super::core::TITLE;
use super::render::{TOP, flattens, visible_with_gaps};
use super::view::{Editor, EditorEvent};
use crate::editor_ui::{TipExt, TipSide, icon, ui_text};
use crate::feishu_theme::{self as theme, Theme};
use crate::model::*;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::rc::Rc;

/// PAGE_MAIN_PADDING: the page's minimum side margin.
const PAD: f32 = crate::delu_mobile::metrics::PAGE_PAD;
/// Kept between an outline in the margin and the text: the block handle (42 wide) fits in it.
const GAP: f32 = 52.;
/// CATALOGUE_MAX_UNFOLD_WIDTH: the widest outline; longer headings end in an ellipsis.
const UNFOLD: f32 = 236.5;
/// The narrowest outline (the 展开目录 button and a short heading).
const CAT_MIN: f32 = 88.;
/// The measured width is rounded up to this step, so typing in a heading seldom changes the layout.
const CAT_STEP: f32 = 20.;
/// EDITOR_MIN_EXTRUDING_WIDTH: the narrowest full-width text column beside a pinned catalogue.
const EDITOR_MIN: f32 = 520.;
/// RESPONSE_MAX.
const RESPONSE_MAX: f32 = 265.;
/// Catalogue padding-top; the pin row (PIN_HEIGHT 40) sits below it.
const CAT_TOP: f32 = 54.;
const PIN_H: f32 = 40.;
/// Item height: a 22px line plus 8px padding-bottom.
const ROW_H: f32 = 30.;
/// Indent per level.
const INDENT: f32 = 14.;
/// A heading this close below the viewport top already counts as current.
const ACTIVE_LINE: f32 = 90.;
/// The floating outline's inset from the pane's left edge.
const FLOAT_X: f32 = 8.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CatMode {
    /// No headings: no catalogue at all.
    #[default]
    None,
    /// The list is shown in the left margin, this wide.
    Pinned(f32),
    /// Only the 展开目录 button.
    Unpinned,
    /// The margin can't hold the opened list: it floats over the text as a glass panel (飞书's narrow outline).
    Forced,
}

/// Side margins of the text column and the catalogue state for one pane width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageLayout {
    pub ml: f32,
    pub mr: f32,
    /// Width of the text column.
    pub content: f32,
    pub cat: CatMode,
}

/// Where a wide page's text starts: the composition (the text and the margin's reserve) centred in
/// the pane, never nearer the left edge than the page's 98 px. At 1440 with the sidebar closed the
/// text starts at 214, not at 98 with all the air on the right (B2-62).
pub fn wide_left(pane_w: f32, content: f32, reserve: f32) -> f32 {
    ((pane_w - content - reserve) / 2.).max(98.)
}

/// `cat`: the outline's measured width, `None` when there's none to show.
/// A centred column never moves for the outline: the outline sits in the
/// left margin when it fits there and floats over the text otherwise. A
/// full-width column (no `max`) narrows for it while it stays readable.
pub fn page_layout(o: f32, max: Option<f32>, cat: Option<f32>, pinned: bool) -> PageLayout {
    let centered = |cat| {
        let m = max.map_or(PAD, |w| ((o - w) / 2.).max(PAD));
        PageLayout {
            ml: m,
            mr: m,
            content: o - 2. * m,
            cat,
        }
    };
    let Some(w) = cat else {
        return centered(CatMode::None);
    };
    if !pinned {
        return centered(CatMode::Unpinned);
    }
    let c = centered(CatMode::Pinned(w));
    match max {
        None if o - w - GAP - PAD >= EDITOR_MIN => PageLayout {
            ml: w + GAP,
            mr: PAD,
            content: o - w - GAP - PAD,
            cat: CatMode::Pinned(w),
        },
        Some(_) if c.ml >= w + GAP => c,
        _ => centered(CatMode::Forced),
    }
}

/// An outline `w` wide (rows whole), clamped and rounded up to a step.
fn cat_width(w: f32) -> f32 {
    ((w / CAT_STEP).ceil() * CAT_STEP).clamp(CAT_MIN, UNFOLD)
}

/// One catalogue row.
#[derive(Clone, Debug)]
pub struct CatEntry {
    pub id: BlockId,
    pub text: SharedString,
    /// 1 for the title and the top heading level present.
    pub level: usize,
    pub h1: bool,
    /// The page list item showing it (or the one hiding it).
    pub item: usize,
}

/// A fingerprint of everything `entries`, `core::heading_orders` and `core::units` are built from: the
/// title and icon, and for every block (cells and children too) its id, kind, fold, number of children,
/// and, for a heading, its level, numbering and text. One walk that allocates nothing (about 0.1 ms for
/// 15,000 blocks), so an edit that leaves it as it was skips building all three again.
pub(super) fn structure_key(doc: &Document) -> u64 {
    use std::hash::{Hash, Hasher};
    fn walk(list: &[Block], h: &mut rustc_hash::FxHasher) {
        for b in list {
            b.id.0.hash(h);
            std::mem::discriminant(&b.kind).hash(h);
            b.folded.hash(h);
            b.children.len().hash(h);
            match &b.kind {
                BlockKind::Heading { level, seq_auto } => {
                    (level, seq_auto).hash(h);
                    b.text.text.hash(h);
                }
                BlockKind::Table(t) => {
                    for row in &t.rows {
                        row.len().hash(h);
                        for cell in row {
                            walk(&cell.blocks, h);
                        }
                    }
                }
                _ => {}
            }
            walk(&b.children, h);
        }
    }
    let mut h = rustc_hash::FxHasher::default();
    doc.title.text.hash(&mut h);
    doc.icon.hash(&mut h);
    walk(&doc.blocks, &mut h);
    h.finish()
}

/// The title plus every heading outside tables and callouts, in page order.
/// Levels are ranks among the heading levels present, so a document of h2
/// and h4 indents only once.
pub fn entries(doc: &Document) -> Vec<CatEntry> {
    fn walk(
        list: &[Block],
        item: &mut usize,
        shown: bool,
        raw: &mut Vec<(BlockId, String, u8, usize)>,
    ) {
        if list.is_empty() {
            return;
        }
        let mut visible = vec![false; list.len()];
        if shown {
            visible_with_gaps(list, TOP)
                .into_iter()
                .for_each(|(i, _)| visible[i] = true);
        }
        for (i, b) in list.iter().enumerate() {
            let row = visible[i];
            if row {
                *item += 1;
            }
            if let BlockKind::Heading { level, .. } = b.kind {
                raw.push((b.id, b.text.text.clone(), level, *item));
            }
            match b.kind {
                BlockKind::Table(_) | BlockKind::Callout { .. } => {}
                _ => walk(&b.children, item, row && flattens(b), raw),
            }
        }
    }
    let mut raw = vec![];
    walk(&doc.blocks, &mut 0, true, &mut raw);
    if raw.is_empty() {
        return vec![];
    }
    // Numbered headings read "1.2 Title".
    let orders = super::core::heading_orders(&doc.blocks);
    for r in &mut raw {
        if let Some(o) = orders.get(&r.0) {
            r.1 = format!("{o} {}", r.1);
        }
    }
    let mut levels: Vec<u8> = raw.iter().map(|r| r.2).collect();
    levels.sort();
    levels.dedup();
    let title = crate::settings::display_title(&doc.title.text);
    // The 文档图标 leads the title entry.
    let title = match &doc.icon {
        Some(icon) => format!("{icon} {title}"),
        None => title.to_string(),
    };
    let mut out = vec![CatEntry {
        id: TITLE,
        text: title.into(),
        level: 1,
        h1: false,
        item: 0,
    }];
    out.extend(raw.into_iter().map(|(id, text, l, item)| CatEntry {
        id,
        text: text.replace('\n', " ").into(),
        level: levels.iter().position(|x| *x == l).unwrap_or(0) + 1,
        h1: l == 1,
        item,
    }));
    out
}

thread_local! {
    /// Last pane size any editor was laid out at, so a newly opened document
    /// gets its margins right on the first frame.
    static PANE: Cell<Size<Pixels>> = const { Cell::new(size(px(1012.), px(736.))) };
}

impl Editor {
    /// The text column's max width: a theme sets 标准 (max-width); 较宽 / 全宽 stay.
    pub(super) fn column_max(&self) -> Option<f32> {
        match self.page_width {
            crate::store::PageWidth::Standard => {
                Some(crate::editor_theme::style().num("page.width"))
            }
            w => w.max(),
        }
    }

    /// On a Wide or Full page, the theme's Default width it is meant to be wider than.
    pub(crate) fn wider_than_default(&self) -> Option<f32> {
        (self.page_width != crate::store::PageWidth::Standard)
            .then(|| crate::editor_theme::style().num("page.width"))
    }

    /// Pane size for this frame's layout: the width the page is laid out at now
    /// (`design::measure`, set in prepaint just before this render) with the page viewport's
    /// height (a frame behind, and unchanged by the sidebar). The page publishes its viewport in
    /// its own prepaint, after this render — using its width would lay the text column and the
    /// margin out for the room the last frame had, so the page sat a half-room off on the frame
    /// the sidebar landed (`design::measure`).
    pub(super) fn pane_size(&self) -> Size<Pixels> {
        let v = self.page.viewport_bounds().size;
        // The measured pane when the wrapper has reported it this frame; on the frame a viewport
        // change invalidates the cached view, the editor renders before the wrapper's prepaint,
        // and the page's own viewport is still the window, not the window less the sidebar. The
        // workspace records the frame's pane width before any of this, so use that instead: the
        // full-window fallback laid the column out 100 px right, clipped, for one frame (web QA
        // 72 N1).
        let w = crate::design::measure::reported_width()
            .map(px)
            .or_else(|| {
                let pane = crate::delu_mobile::metrics::pane_w();
                (pane > 0.).then_some(px(pane))
            })
            .unwrap_or(v.width);
        if v.width > px(0.) {
            let size = size(w, v.height);
            PANE.with(|p| p.set(size));
            size
        } else {
            PANE.with(|p| p.get())
        }
    }

    /// Width of the text column.
    pub(super) fn content_width(&self) -> f32 {
        self.layout.content
    }

    /// How far a wide page-level table may reach past the text column on
    /// each side: to the page's minimum margin, as in Feishu, but not over
    /// a pinned catalogue (nor nearer to it than that margin).
    pub(super) fn bleed(&self) -> (f32, f32) {
        let l = match self.layout.cat {
            CatMode::Pinned(u) => self.layout.ml - PAD - u.min(RESPONSE_MAX),
            _ => self.layout.ml - PAD,
        };
        (l.max(0.), (self.layout.mr - PAD).max(0.))
    }

    /// Recomputes the outline and the page margins for this frame.
    pub(super) fn update_catalogue(&mut self, window: &mut Window) {
        // Typing inside a paragraph changes the generation but not what the outline, the heading numbers
        // and the cursor units are built from: they are built again only when `structure_key` moves.
        if self.cat_generation != Some(self.core.generation) {
            self.cat_generation = Some(self.core.generation);
            let key = structure_key(&self.core.doc);
            if self.struct_key != Some(key) {
                self.struct_key = Some(key);
                self.struct_gen += 1;
                self.cat_entries = Rc::new(entries(&self.core.doc));
            }
        }
        let key = (self.struct_gen, theme::ui_family());
        if self.cat_width.0 != Some(key) {
            self.cat_width = (Some(key), self.measure_catalogue(window));
        }
        let o = f32::from(self.pane_size().width);
        // 外观 › 文档大纲 off, or 专注模式: as a document without headings, no outline and no button.
        // On a phone (Compact) there is no beside-the-text placement at all (spec §5.1): the
        // outline lives in the ⋯ menu's sheet, whatever the stored pin says, and the stored
        // preference is not touched.
        let shown = !crate::settings::prefs().hide_outline
            && !self.focus_mode
            && !self.cat_entries.is_empty()
            && !crate::delu_mobile::metrics::current().phone();
        // Delu's margin sits beside the text: the page is laid out in what is left
        // of the pane and the margin's width is added back on the right.
        // beside the text the margin gives way before the measure does (metrics::column_room)
        let beside = self.margin.reserve.get() > 0.;
        let (gap, margin_w) = crate::delu_mobile::metrics::column_room(
            o - 2. * PAD,
            crate::delu_reader::state::COLUMN_GAP,
        );
        let reserve = if beside {
            (gap + margin_w).min((o - 480.).max(0.))
        } else {
            0.
        };
        let (gap, margin_w) = if beside {
            (gap, margin_w)
        } else {
            (
                crate::delu_reader::state::COLUMN_GAP,
                crate::delu_reader::state::MARGIN_W,
            )
        };
        crate::delu_mobile::metrics::set_column_gap(gap);
        self.layout = page_layout(
            o - reserve,
            self.column_max(),
            shown.then_some(self.cat_width.1),
            self.cat_pinned,
        );
        self.layout.mr += reserve;
        // design/mockup.html `.doc`: the text starts 98 px in at the narrowest (34 padding, 64 for
        // the handles), the margin 52 px after it; wider panes share the surplus with the right,
        // so text and margin stay centred as one group (B2-62)
        if let Some(w) = self
            .column_max()
            .filter(|w| reserve > 0. && o >= 98. + w + reserve + 24.)
        {
            let left = wide_left(o, w, reserve);
            (self.layout.ml, self.layout.content, self.layout.mr) = (left, w, o - left - w);
        }
        // phones and tablets (design-notes 11.2): the page anatomy of the layout, in the pane
        {
            let layout = crate::delu_mobile::metrics::current();
            crate::delu_mobile::metrics::set_margin_w(margin_w);
            if let Some(c) = crate::delu_mobile::metrics::columns(
                layout,
                o,
                crate::delu_mobile::metrics::current_shape(),
                crate::delu_mobile::touch_density(),
            ) {
                (self.layout.ml, self.layout.content, self.layout.mr) =
                    (c.text_x, c.text_w, (o - c.text_x - c.text_w).max(0.));
                // those layouts place their cards themselves
                crate::delu_mobile::metrics::set_column_gap(crate::delu_reader::state::COLUMN_GAP);
                if crate::delu_mobile::metrics::current_shape()
                    == crate::delu_mobile::metrics::MarginShape::Column
                {
                    crate::delu_mobile::metrics::set_margin_w(c.margin_w);
                }
            }
        }
        self.margin
            .column
            .set((self.layout.ml, self.layout.content));
        // The text column's width for the animated re-wrap: a change here (the sidebar's room
        // landing, a window or panel resize, focus mode, the margin appearing) glides the visible
        // words from their old places to the new ones (reflow_anim).
        // A text drag owns the paint: the re-wrap stands down for its duration (a width change
        // during a drag snaps rather than pulls glyphs out from under the pointer).
        if self.text_drag.is_some() {
            self.reflow.borrow_mut().cancel();
        }
        let animate = self.text_drag.is_none();
        let width_changed = self
            .reflow
            .borrow_mut()
            .set_width(self.layout.content, animate);
        // The column's painted place, for a glide when it moves without the sidebar's own slide
        // (a window or panel resize, the landing's re-centring). The slide owns its frames, but a
        // frame that changed the text column's width re-centres it: that glide starts here even if
        // the sidebar's own slide is still running (the landing is that frame).
        if let Some(left) = crate::design::measure::reported_left() {
            let settled = !crate::delu_mobile::metrics::sidebar_moving() || width_changed;
            self.reflow
                .borrow_mut()
                .set_column(left + self.layout.ml, settled, animate);
        }
        // A held drag's speculative layout is only valid at the width it was built at. Drop it
        // here, inside the resize frame, rather than painting old deltas over the new wrap
        // (web QA 77 NF1). The re-wrap itself stays cancelled for the drag's duration.
        if self
            .text_drag
            .as_ref()
            .is_some_and(|d| (self.layout.content - d.layout_width).abs() > 0.5)
        {
            self.drop_stale_text_drag_tables(self.layout.content);
            window.request_animation_frame();
        }
    }

    /// The outline's width with every row whole (semibold, as the current row
    /// is drawn), between `CAT_MIN` and `UNFOLD`, rounded up to `CAT_STEP`.
    fn measure_catalogue(&self, window: &mut Window) -> f32 {
        let mut style = window.text_style();
        style.font_family = theme::ui_family().into();
        style.font_weight = FontWeight::SEMIBOLD;
        let widest = self
            .cat_entries
            .iter()
            .map(|e| {
                let size = if e.id == TITLE { 14. } else { 13. };
                let runs = crate::editor_ui::ui_runs(
                    &e.text,
                    &TextStyle {
                        font_size: px(size).into(),
                        ..style.clone()
                    },
                    &[],
                    style.color,
                );
                INDENT * (e.level - 1) as f32
                    + f32::from(
                        window
                            .text_system()
                            .shape_line(e.text.clone(), px(size), &runs, None)
                            .width,
                    )
            })
            .fold(0., f32::max);
        // the 4 inset, the 16 fold arrow, the list's 11 trailing, and 2 to spare the ellipsis
        cat_width(widest + 33.)
    }

    /// Scroll-spy: the last heading at most 90px below the viewport top. A
    /// caret move without scrolling selects the heading above the caret.
    /// Runs at paint time, once this frame's block bounds are known; returns
    /// whether the active row changed.
    pub(super) fn update_active(&mut self) -> bool {
        let before = self.cat_active;
        self.spy();
        self.cat_active != before
    }

    fn spy(&mut self) {
        let top = self.page.logical_scroll_top();
        let scroll = (top.item_ix, f32::from(top.offset_in_item).to_bits());
        let head = self.core.sel.head.block;
        let entries = self.cat_entries.clone();
        if entries.is_empty() {
            self.cat_active = None;
            return;
        }
        let scrolled = self.cat_seen.0 != scroll;
        let moved = self.cat_seen.1 != head;
        self.cat_seen = (scroll, head);
        // A clicked entry stays active through its jump (even when the page
        // can't scroll it up to the top).
        if let Some(id) = self.cat_jump
            && entries.iter().any(|e| e.id == id)
            && !moved
        {
            if self.reveal.is_none() {
                self.cat_jump = None;
            }
            return;
        }
        self.cat_jump = None;
        if moved && !scrolled {
            let at = self.item_of_block(head);
            self.cat_active = entries.iter().rev().find(|e| e.item <= at).map(|e| e.id);
        } else if scrolled
            || self
                .cat_active
                .is_none_or(|id| !entries.iter().any(|e| e.id == id))
        {
            let view = self.page.viewport_bounds();
            let bounds = self.block_bounds.borrow();
            self.cat_active = entries
                .iter()
                .rev()
                .find(|e| {
                    e.id == TITLE
                        || e.item < top.item_ix
                        || bounds
                            .get(&e.id)
                            .is_some_and(|b| b.top() - view.top() <= px(ACTIVE_LINE))
                })
                .map(|e| e.id);
        }
    }

    fn item_of_block(&self, id: BlockId) -> usize {
        self.item_of(id).unwrap_or(0)
    }

    pub(super) fn set_cat_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.cat_pinned = pinned;
        cx.emit(EditorEvent::Catalogue(pinned));
        cx.notify();
    }

    /// For the phone's outline sheet: jump there exactly as a desktop catalogue row does.
    pub(crate) fn jump_to_heading_pub(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.jump_to_heading(id, cx)
    }

    /// The phone sheet's snapshot: the catalogue entries and the scroll-spy active heading.
    pub(crate) fn outline_snapshot(&self) -> (Rc<Vec<CatEntry>>, Option<BlockId>) {
        (self.cat_entries.clone(), self.cat_active)
    }

    /// Whether the phone's ⋯ menu may offer the outline: the note has headings.
    pub(crate) fn has_outline(&self) -> bool {
        !self.cat_entries.is_empty()
    }

    #[cfg(test)]
    /// Tests: pin state as the stored preference would set it, without the round-trip.
    pub(crate) fn set_catalogue_stored_pinned(&mut self, pinned: bool, _cx: &mut Context<Self>) {
        self.cat_pinned = pinned;
    }

    fn jump_to_heading(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.cat_active = Some(id);
        self.cat_jump = Some(id);
        if id == TITLE {
            self.page.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
        } else {
            self.core.unfold_to(id);
            if self.core.dirty {
                self.core.dirty = false;
                cx.emit(super::view::EditorEvent::Changed);
            }
            self.reveal = Some((super::render::Reveal::Block(id), 0));
        }
        cx.notify();
    }

    /// A `#heading` link: the outline's jump, with the caret at the heading.
    pub(super) fn go_to_heading(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.jump_to_heading(id, cx);
        self.fx.arm_jump();
        self.core.sel = super::core::Selection::caret(super::core::Pos::new(id, 0));
    }

    pub(super) fn render_catalogue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mode = self.layout.cat;
        if mode == CatMode::None {
            return None;
        }
        let floating = mode == CatMode::Forced;
        let pinned = self.cat_pinned;
        let pin = crate::design::Button::ghost(SharedString::from(format!("cat-pin-{pinned}")))
            .sized(crate::design::ButtonSize::Xs)
            .debug_selector(|| format!("cat-pin-{pinned}"))
            .absolute()
            // where it is in the margin, as the panel floats out of it
            .left(px(if floating { 14. - FLOAT_X } else { 14. }))
            .top(px(10.))
            .child(icon(
                if pinned {
                    "catalogue-collapse"
                } else {
                    "catalogue-list"
                },
                16.,
                crate::design::color::muted_foreground(),
            ))
            .tip_label(
                if pinned {
                    crate::settings::text("收起目录")
                } else {
                    crate::settings::text("展开目录")
                }
                .into(),
                TipSide::Above,
            )
            .on_click(cx.listener(move |ed, _, _, cx| ed.set_cat_pinned(!pinned, cx)));

        let pane = self.pane_size();
        let list_w = match mode {
            CatMode::Pinned(u) => Some(u.min(RESPONSE_MAX) - 4.),
            CatMode::Forced => {
                Some(self.cat_width.1.min(f32::from(pane.width) - 2. * FLOAT_X) - 4.)
            }
            _ => None,
        };
        let top = CAT_TOP;
        let body = list_w.map(|w| {
            self.catalogue_list(w, f32::from(pane.height) - top - PIN_H - 40., window, cx)
        });
        Some(
            div()
                .id("catalogue")
                .debug_selector(|| "catalogue".into())
                .absolute()
                .left(px(if floating { FLOAT_X } else { 0. }))
                .top(px(top))
                .pl(px(4.))
                .pt(px(PIN_H))
                .block_mouse_except_scroll()
                .cursor(CursorStyle::Arrow)
                .when(list_w.is_none(), |d| d.w(px(42.)).h(px(PIN_H)).pt_0())
                // Glass over the text: the popover's face, translucent, with its ring and drop, so
                // the list reads as a layer above the page, not as text over text.
                .when(floating, |d| {
                    d.bg(crate::design::alpha(crate::design::color::popover(), 0.95))
                        .rounded(px(crate::design::R))
                        .shadow(crate::design::shadow::popover())
                        .child(super::text::covers_caret(&self.caret_sink))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(pin)
                .children(body)
                .into_any_element(),
        )
    }

    fn catalogue_list(
        &mut self,
        width: f32,
        max_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Catalogue-only folding: hide everything deeper below a folded row.
        let entries = self.cat_entries.clone();
        let mut rows: Vec<(CatEntry, bool)> = vec![];
        let mut hide_below: Option<usize> = None;
        for (i, e) in entries.iter().enumerate() {
            if let Some(l) = hide_below {
                if e.level > l {
                    continue;
                }
                hide_below = None;
            }
            let parent = e.id != TITLE && entries.get(i + 1).is_some_and(|n| n.level > e.level);
            if parent && self.cat_collapsed.contains(&e.id) {
                hide_below = Some(e.level);
            }
            rows.push((e.clone(), parent));
        }
        let active = self.cat_active;
        if active != self.cat_shown_active {
            self.cat_shown_active = active;
            if let Some(ix) = rows.iter().position(|(e, _)| Some(e.id) == active) {
                self.cat_scroll.scroll_to_item(ix, ScrollStrategy::Top);
            }
        }
        let collapsed = self.cat_collapsed.clone();
        let mut style = window.text_style();
        style.font_family = theme::ui_family().into();
        let entity = cx.entity();
        let n = rows.len();
        let rows = Rc::new(rows);
        let h = (n as f32 * ROW_H + 22.).min(max_h.max(ROW_H));
        let scrolls = n as f32 * ROW_H + 22. > h;
        // a list that scrolls runs out to the side, its rows `room_for` clear of the shared scrollbar's lane
        let text_w = if scrolls {
            width - crate::design::scroll::room_for(0.)
        } else {
            width - 11.
        };
        let list = uniform_list("catalogue-list", n, move |range, window, _| {
            range
                .map(|ix| {
                    let (e, parent) = &rows[ix];
                    let folded = collapsed.contains(&e.id);
                    let title = e.id == TITLE;
                    let size = if title { 14. } else { 13. };
                    let indent = INDENT * (e.level - 1) as f32;
                    let avail = text_w - indent - 16.;
                    let runs = crate::editor_ui::ui_runs(
                        &e.text,
                        &TextStyle {
                            font_size: px(size).into(),
                            ..style.clone()
                        },
                        &[],
                        style.color,
                    );
                    let full_w = window
                        .text_system()
                        .shape_line(e.text.clone(), px(size), &runs, None)
                        .width;
                    // The outline: calm secondary rows, the current one in full text colour.
                    let on = Some(e.id) == active;
                    let color = if on {
                        Theme::text()
                    } else {
                        Theme::text_caption()
                    };
                    let (id, ent, ent2) = (e.id, entity.clone(), entity.clone());
                    let group = SharedString::from(format!("cat-row-{ix}"));
                    let row = div()
                        .id(("cat-row", ix))
                        .group(group.clone())
                        .w(px(text_w))
                        .h(px(ROW_H))
                        .pb(px(8.))
                        .pl(px(indent))
                        .flex()
                        .cursor_default()
                        .child(
                            div()
                                .id(("cat-fold", ix))
                                .flex_none()
                                .w(px(16.))
                                .h(px(22.))
                                .px(px(3.))
                                .py(px(6.))
                                .when(*parent, |d| {
                                    d.aria_label(if folded { "Unfold" } else { "Fold" })
                                        .child(
                                            div()
                                                .size(px(10.))
                                                .when(!folded, |d| {
                                                    d.opacity(0.).group_hover(group.clone(), |s| {
                                                        s.opacity(1.)
                                                    })
                                                })
                                                .child(
                                                    icon(
                                                        if folded {
                                                            "triangle-right"
                                                        } else {
                                                            "triangle-down"
                                                        },
                                                        10.,
                                                        Theme::icon(),
                                                    )
                                                    .hover(|s| s.text_color(Theme::text())),
                                                ),
                                        )
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            ent2.update(cx, |ed, cx| {
                                                if !ed.cat_collapsed.remove(&id) {
                                                    ed.cat_collapsed.insert(id);
                                                }
                                                cx.notify();
                                            });
                                        })
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(22.))
                                .text_size(px(size))
                                .line_height(px(22.))
                                .when(title || e.h1 || on, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .text_color(color)
                                .hover(|s| s.text_color(Theme::text()))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(ui_text(e.text.clone())),
                        )
                        .on_click(move |_, _, cx| {
                            ent.update(cx, |ed, cx| ed.jump_to_heading(id, cx))
                        });
                    if f32::from(full_w) > avail {
                        row.tip_label(e.text.to_string(), TipSide::Right)
                    } else {
                        row
                    }
                })
                .collect()
        })
        .track_scroll(&self.cat_scroll)
        .w(px(if scrolls { width } else { width - 11. }))
        .h(px(h))
        // A list that scrolls ends 44 below its last row: GPUI 0.2's
        // uniform_list counted the bottom padding twice.
        .pb(px(if scrolls { 44. } else { 22. }));
        // A list that scrolls keeps the wheel: the page under it stays put.
        let handle = self.cat_scroll.0.borrow().base_handle.clone();
        div()
            .relative()
            .w(px(width))
            .when(scrolls, |d| d.on_scroll(|_, _, cx| cx.stop_propagation()))
            .child(list)
            .child(self.cat_bar.render(&handle))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::wide_left;

    #[test]
    fn a_wide_page_is_centred_and_never_hugs_the_left() {
        // the design's own anatomy: 620 text and a 392 margin reserve (52 gap + 340 cards)
        assert_eq!(wide_left(1440., 620., 392.), 214.);
        assert_eq!(wide_left(1324., 620., 392.), 156.);
        // the mockup's sidebar-open pane: the 98 px inset is the floor
        assert_eq!(wide_left(1192., 620., 392.), 98.);
        assert_eq!(wide_left(900., 620., 392.), 98.);
    }

    use super::{CAT_MIN, CatMode, PageLayout, UNFOLD, cat_width, page_layout};

    #[test]
    fn outline_fits_in_the_margin_without_moving_the_text() {
        // 标准 (820) in a wide pane: the margin holds a short outline, the column stays centred.
        let l = page_layout(1380., Some(820.), Some(140.), true);
        assert_eq!((l.ml, l.mr, l.cat), (280., 280., CatMode::Pinned(140.)));
        assert_eq!(page_layout(1380., Some(820.), Some(140.), false).ml, l.ml);
        // a long outline in the same pane floats instead of pushing the column
        let l = page_layout(1380., Some(820.), Some(236.5), true);
        assert_eq!((l.ml, l.mr, l.cat), (280., 280., CatMode::Forced));
    }

    #[test]
    fn narrow_panes_float_the_outline() {
        for o in [500., 800., 1000., 1150.] {
            let l = page_layout(o, Some(820.), Some(140.), true);
            assert_eq!(l.cat, CatMode::Forced, "{o}");
            assert_eq!(
                l,
                page_layout(o, Some(820.), Some(140.), false).with_cat(CatMode::Forced)
            );
        }
    }

    #[test]
    fn the_column_never_jumps_while_resizing() {
        // A centred column's margins follow the pane alone, whatever the outline does.
        let mut o = 400.;
        while o < 2400. {
            for w in [CAT_MIN, 180., UNFOLD] {
                let (a, b) = (
                    page_layout(o, Some(820.), Some(w), true),
                    page_layout(o, Some(820.), None, true),
                );
                assert_eq!((a.ml, a.mr), (b.ml, b.mr));
            }
            o += 0.5;
        }
    }

    #[test]
    fn scaled_displays_centre_the_column_with_a_fixed_outline() {
        // Windows at 125% / 150% / 175%: panes of fractional logical width. The column stays
        // centred and the outline keeps its own width, whatever share of the window that is.
        for scale in [1.25f32, 1.5, 1.75] {
            for phys in [1366., 1600., 1920., 2560., 3840.] {
                let o = phys / scale - 280.;
                for (max, w) in [(820., 140.), (1020., 236.5)] {
                    let l = page_layout(o, Some(max), Some(w), true);
                    assert!((l.ml - l.mr).abs() < 1e-3, "{scale} {phys}: {l:?}");
                    assert!(
                        matches!(l.cat, CatMode::Pinned(x) if x == w) || l.cat == CatMode::Forced,
                        "{scale} {phys}: {l:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn full_width_narrows_for_the_outline_while_readable() {
        let l = page_layout(1200., None, Some(160.), true);
        assert_eq!((l.ml, l.mr, l.cat), (212., 66., CatMode::Pinned(160.)));
        assert_eq!(
            page_layout(700., None, Some(160.), true).cat,
            CatMode::Forced
        );
    }

    #[test]
    fn widths_round_up_within_bounds() {
        assert_eq!(cat_width(30.), CAT_MIN);
        assert_eq!(cat_width(90.), 100.);
        assert_eq!(cat_width(141.), 160.);
        assert_eq!(cat_width(400.), UNFOLD);
    }

    impl PageLayout {
        fn with_cat(self, cat: CatMode) -> Self {
            PageLayout { cat, ..self }
        }
    }
}
