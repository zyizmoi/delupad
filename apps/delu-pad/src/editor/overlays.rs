//! Floating UI over the page: block handle, slash / "+" menu, block menu,
//! text toolbar with its dropdowns, color panels, link editor, code
//! language picker and the callout emoji picker (design-spec §4).

use super::core::{Pos, TITLE};
use super::menus::{self, SLASH_ITEMS, TURN_ITEMS};
use super::table::CellSelKind;
use super::view::{BlockAct, BlockSub, CtxKind, Editor, Mark, Menu};
use crate::design::menu::{Opened, PAD, SEP_H, row_h};
use crate::design::toolbar::{TOOLBAR_H, TOOLBAR_PAD, toolbar_layout};
use crate::design::{
    Button, ButtonSize, Field, FieldSize, MenuItem, MenuSeparator, Popover, Textarea, color,
};
use crate::design::{ButtonGroup, ButtonGroupSeparator, Toggle, Toolbar};
use crate::editor_ui::{TipExt, icon};
use crate::feishu_theme::{self as theme, Theme};
use crate::model::*;
use crate::window_frame::RoundWindow as _;
use gpui::{prelude::FluentBuilder, *};

const SLASH_W: f32 = 312.;
const SLASH_MAX_H: f32 = 470.;
/// The phone's docked list (design/mockup-mobile.html, phone-slash).
const PHONE_SLASH_H: f32 = 226.;

impl Editor {
    /// Height (px) of the phone slash list and the toolbar under it while the menu is open, else 0:
    /// the page keeps the caret line above it.
    pub(super) fn phone_slash_dock(&self) -> f32 {
        if self.slash.is_some()
            && crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
        {
            PHONE_SLASH_H + 1. + crate::delu_mobile::toolbar::HEIGHT
        } else {
            0.
        }
    }
}
pub(super) const MENU_W: f32 = crate::design::menu_w::MD;
/// Table handle: 44.5 left of the grid, centred on the column-dot row 16.5 above it.
const TABLE_HANDLE_DX: f32 = 44.5;
const TABLE_HANDLE_DY: f32 = 16.5 + 13.;
/// The handle's height under a pointer.
const HANDLE_H: f32 = 26.;
/// The selection toolbar's items (design::toolbar): Highlight, Note, Copy and the
/// Aa toggle form the primary row; the format group behind Aa adds turn-into,
/// align (rich documents only), the eight marks (the two link kinds counted among them),
/// and the grid/more button. Highlight and Note come first because they are what
/// the app is for (DESIGN.md §7); their widths carry their labels.
fn toolbar_widths(
    md: bool,
    format_open: bool,
    from_plain: bool,
    all_plain: bool,
    highlight: f32,
    note: f32,
    copy: f32,
    aa: f32,
) -> Vec<f32> {
    use crate::design::toolbar::w;
    let mut v = if all_plain {
        vec![copy, aa]
    } else {
        vec![highlight, note, copy, aa]
    };
    if format_open {
        v.extend([w::SEPARATOR, w::DROPDOWN]);
        if !md && !all_plain {
            v.extend([w::DROPDOWN, w::SEPARATOR])
        }
        // bold, strike, italic, underline and code; then the two links and the equation
        v.extend(std::iter::repeat_n(
            w::TOGGLE,
            if all_plain { 0 } else { 5 },
        ));
        v.extend(std::iter::repeat_n(
            w::TOGGLE,
            if from_plain { 0 } else { 3 },
        ));
        if !md && !all_plain {
            v.push(w::SPLIT)
        }
        v.extend([w::SEPARATOR, w::BUTTON]);
    }
    v
}

/// The x of the colour split in the open format group (a Markdown page and plain text draw
/// none): the third from the end, before the separator and the grid button.
fn color_x(at_x: &[f32]) -> f32 {
    at_x.iter().rev().nth(2).copied().unwrap_or(0.)
}

impl Editor {
    /// Aa's group is open for this selection: it closes when the selection
    /// collapses or its first block changes (`toolbar` resets the stored state).
    fn tb_format_open(&self) -> bool {
        self.tb_format
            && !self.core.sel.is_collapsed()
            && self.tb_format_block == Some(self.core.ordered().0.block)
    }
}
/// Callout hover bar: a toolbar with the palette button; it floats 9px
/// above the callout, centred on it.
const CALLOUT_BAR_W: f32 = TOOLBAR_PAD + crate::design::toolbar::w::BUTTON + TOOLBAR_PAD;
const CALLOUT_BAR_H: f32 = TOOLBAR_H;
const CALLOUT_PANEL_W: f32 = 230.;

/// Place `el` at `rel` (content-column coordinates), above everything else.
pub(super) fn at(rel: Point<Pixels>, corner: Anchor, el: impl IntoElement) -> AnyElement {
    // The keyboard covers the window's foot. A menu hanging below its point counts it as part of
    // its own height, so snapping into the window also lifts it clear of the keyboard (GPUI snaps
    // only what leaves the window).
    let (keyboard, margin) = match corner {
        Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => (
            crate::delu_mobile::insets::keyboard(),
            crate::delu_mobile::insets::margin_under_keyboard(8.),
        ),
        _ => (0., crate::delu_mobile::insets::margin(8.)),
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(
            deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Local)
                    .position(rel)
                    .anchor(corner)
                    .snap_to_window_with_margin(margin)
                    .child(div().pb(px(keyboard)).child(el)),
            )
            .with_priority(1),
        )
        .into_any_element()
}

/// `at` for a submenu beside the menu spanning `menu` (content-column coordinates, its top the
/// submenu's): on its right, or its left when the right has no room (`design::beside`).
pub(super) fn at_beside(menu: Bounds<Pixels>, gap: f32, el: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(
            deferred(
                crate::design::beside(menu, gap, false)
                    .position_mode(AnchoredPositionMode::Local)
                    .child(el),
            )
            .with_priority(1),
        )
        .into_any_element()
}

pub fn kind_icon(k: &BlockKind) -> &'static str {
    match k {
        BlockKind::Text => "type",
        BlockKind::Heading { level, .. } => match level {
            1 => "heading-1",
            2 => "heading-2",
            3 => "heading-3",
            4 => "heading-4",
            5 => "heading-5",
            6 => "heading-6",
            _ => "heading-6",
        },
        BlockKind::Bullet => "list",
        BlockKind::Ordered { .. } => "list-ordered",
        BlockKind::Todo { .. } => "todo",
        BlockKind::Code { .. } => "braces",
        BlockKind::Quote => "quote",
        BlockKind::Callout { .. } => "callout",
        BlockKind::Divider => "divider",
        BlockKind::Image { .. } => "image",
        BlockKind::Table(_) => "table",
        BlockKind::Grid | BlockKind::Column { .. } => "columns-2",
        BlockKind::Raw { .. } | BlockKind::Clash(_) => "file-text",
        BlockKind::SubPageList => "list-tree",
        BlockKind::Countdown(_) => "timer",
        BlockKind::File(_) => "paperclip",
    }
}

/// Handle icon tint, same per-family colours as the slash menu.
#[cfg_attr(
    all(target_family = "wasm", not(feature = "dev-seed")),
    expect(
        dead_code,
        reason = "native-only: the gallery draws these block tints; the release web build has no gallery"
    )
)]
pub fn kind_color(k: &BlockKind) -> Hsla {
    theme::c(match k {
        BlockKind::Bullet
        | BlockKind::Ordered { .. }
        | BlockKind::Todo { .. }
        | BlockKind::Grid
        | BlockKind::Column { .. } => menus::INDIGO,
        BlockKind::Code { .. } => menus::GREEN,
        BlockKind::Divider | BlockKind::Callout { .. } => menus::ORANGE,
        BlockKind::Image { .. } => menus::YELLOW,
        BlockKind::Table(_) => menus::TEAL,
        BlockKind::Raw { .. } => menus::NEUTRAL,
        BlockKind::Countdown(_) => menus::ORANGE,
        BlockKind::File(_) => menus::WATHET,
        _ => menus::BLUE,
    })
}

/// A menu row: the editor's glyph (most aren't in the shell's set), the
/// label, a chevron when it opens a submenu (lit while that is open).
pub(super) fn row(
    id: impl Into<ElementId>,
    icon_name: &str,
    label: impl Into<SharedString>,
    sub: bool,
    open: bool,
) -> MenuItem {
    MenuItem::new(id)
        .editor_icon(icon_name.to_string())
        .label(crate::settings::label(label.into()))
        .submenu(sub)
        .open(open)
}

/// A row that wouldn't apply: greyed, no hover.
pub(super) fn row_off(
    id: impl Into<ElementId>,
    icon_name: &str,
    label: impl Into<SharedString>,
) -> MenuItem {
    MenuItem::new(id)
        .editor_icon(icon_name.to_string())
        .label(crate::settings::label(label.into()))
        .disabled(true)
}

/// A 24pt tool with an 18pt editor glyph: the menus' icon grids (the
/// toolbars use design::toolbar). The glyph is `foreground` (shadcn's
/// ghost and Toggle glyphs take the text's colour); on shows only in the
/// fill: they sit on a popover, whose ground hides ghost's `muted` pressed
/// fill in the dark, so a pressed or keyboard-picked tool takes `accent`.
fn tool(id: impl Into<ElementId>, ic: &str, on: bool) -> Button {
    Button::ghost(id)
        .sized(ButtonSize::Xs)
        .selected(on)
        .when(on, |d| d.bg(color::accent()))
        .child(icon(ic, 18., color::foreground()))
}

/// What a screen reader calls a swatch: "Light red background", or "No background".
fn colour_name(colour: Option<&str>, of: &str) -> SharedString {
    let Some(colour) = colour else {
        return format!("No {of}").into();
    };
    let mut words = colour.replace('-', " ");
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!("{words} {of}").into()
}

/// Color-panel swatch: 26 outer with a 2px ring (blue when selected), 22 inner.
/// Font swatches and the "none" swatch carry a hairline; filled ones don't.
fn swatch(
    id: impl Into<ElementId>,
    name: SharedString,
    sel: bool,
    hairline: bool,
    inner: Div,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .aria_selected(sel)
        .size(px(26.))
        .rounded(px(4.))
        .border_2()
        .border_color(if sel {
            Theme::primary_500()
        } else {
            transparent_black()
        })
        .cursor_default()
        .child(
            inner
                .size(px(22.))
                .rounded(px(2.))
                .when(hairline && !sel, |d| {
                    d.border_1().border_color(Theme::swatch_border())
                }),
        )
}

fn font_swatch(hex: u32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(14.))
        .text_color(theme::c(hex))
        .child("A")
}

/// White square crossed by a grey diagonal: "no color".
fn none_swatch() -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .bg(crate::theme::raised(Theme::bg_body()))
        .child(icon("swatch-none", 20., Theme::block_placeholder()))
}

fn color_title(t: &'static str) -> Div {
    div()
        .mt(px(7.))
        .mb(px(4.))
        .text_size(px(12.))
        .line_height(px(20.))
        .text_color(Theme::text())
        .child(crate::settings::text(t))
}

/// 在下方添加 ›: hovering opens the insert panel next to the handle menu.
/// → on a row of the handle's menu opens its submenu (`MenuItem::opens`).
fn opens_sub(s: BlockSub, cx: &Context<Editor>) -> impl Fn(&mut Window, &mut App) + 'static {
    let editor = cx.entity().downgrade();
    move |_, cx| {
        let _ = editor.update(cx, |e, cx| {
            if let Some(Menu::Block { sub, .. }) = &mut e.menu {
                *sub = Some(s);
                cx.notify();
            }
        });
    }
}

fn add_below_row(open: bool, cx: &Context<Editor>) -> MenuItem {
    row(
        "bm-add",
        "square-plus",
        crate::settings::tr("在下方添加", "Add below"),
        true,
        open,
    )
    .on_mouse_move(crate::design::sub_move(cx.listener(
        |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
            if let Some(Menu::Block { sub, .. }) = &mut e.menu
                && !matches!(sub, Some(BlockSub::Add(_)))
            {
                *sub = Some(BlockSub::Add(usize::MAX));
                e.slash_scroll.set_offset(Point::default());
                cx.notify();
            }
        },
    )))
    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A menu separator that can take the pointer (leaving a submenu's row).
pub(super) fn separator_h() -> Div {
    div().flex_none().child(MenuSeparator::new())
}

/// A layout lookup an overlay depends on; re-checked after paint so an
/// overlay placed from a stale frame is redrawn at the fresh position.
#[derive(Clone, Copy, PartialEq)]
pub enum Probe {
    Point(Pos),
    Block(BlockId),
    /// A table bar segment: (table, column bar?, index).
    Bar(BlockId, bool, usize),
    /// An image's box.
    Image(BlockId),
    File(BlockId),
    /// A 按钮's box.
    Button(Pos),
}

impl Editor {
    pub(super) fn probe(&self, p: Probe) -> Option<Bounds<Pixels>> {
        match p {
            Probe::Point(pos) => {
                let cache = self.cache.borrow();
                let l = cache.get(&pos.block)?;
                Some(Bounds::new(
                    l.position_for(pos.offset),
                    size(px(0.), l.line_height),
                ))
            }
            Probe::Block(id) => self.block_bounds.borrow().get(&id).copied(),
            Probe::Bar(t, cols, i) => self.tables.geo.borrow().get(&(t, cols, i)).copied(),
            Probe::Image(id) => self.img.boxes.borrow().get(&id).copied(),
            Probe::File(id) => self.file.boxes.borrow().get(&id).copied(),
            Probe::Button(p) => self.button_rect(p),
        }
    }

    pub(super) fn probed(&self, p: Probe) -> Option<Bounds<Pixels>> {
        let v = self.probe(p);
        self.probes.borrow_mut().push((p, v));
        v
    }

    pub(super) fn rel(&self, p: Point<Pixels>) -> Point<Pixels> {
        let o = self.content_origin.get();
        point(p.x - o.x, p.y - o.y)
    }

    /// Caret top-left and line height for a position (last frame).
    pub(super) fn point_of(&self, p: Pos) -> Option<(Point<Pixels>, Pixels)> {
        self.probed(Probe::Point(p))
            .map(|b| (b.origin, b.size.height))
    }

    pub(super) fn block_rect(&self, id: BlockId) -> Option<Bounds<Pixels>> {
        self.probed(Probe::Block(id))
    }

    /// Handle bounds (window coords) for a block: centered on its first line.
    pub(super) fn handle_rect(&self, id: BlockId, add: bool) -> Option<Bounds<Pixels>> {
        let b = self.block_rect(id)?;
        let (top, lh) = {
            let first = self.probed(Probe::Point(Pos::new(id, 0)));
            match (self.core.kind_of(id), first) {
                (Some(BlockKind::Code { .. }), _) => (b.top() + px(3.), px(26.)),
                (_, Some(l)) => (l.top(), l.size.height),
                _ => (b.top(), px(26.).min(b.size.height)),
            }
        };
        let (left, w, h) = self.handle_box(id, add);
        let top = if matches!(self.core.kind_of(id), Some(BlockKind::Table(_))) {
            b.top() - px(TABLE_HANDLE_DY + (h - HANDLE_H) / 2.)
        } else {
            top + (lh - px(h)) / 2.
        };
        Some(Bounds::new(
            point(b.left() + px(left), top),
            size(px(w), px(h)),
        ))
    }

    /// The handle's left edge from its block's, its width and its height. It never leaves the
    /// column's left margin (a phone's gutter is 32), and under a finger it is one button 44 high
    /// and gutter-wide, up to 44 (design-notes, "Touch targets").
    fn handle_box(&self, id: BlockId, add: bool) -> (f32, f32, f32) {
        let margin = self.layout.ml;
        let table = !add && matches!(self.core.kind_of(id), Some(BlockKind::Table(_)));
        let dx = if table {
            -TABLE_HANDLE_DX
        } else {
            self.handle_dx(id, add)
        };
        if !crate::delu_mobile::touch_density() {
            let w = if add { 28. } else { 42. };
            return (dx.max(-margin), w, HANDLE_H);
        }
        let w = margin.min(44.);
        // what a fold arrow or a quote's bar already moves it by
        let aside = if table {
            0.
        } else {
            dx - if add { -34. } else { -48. }
        };
        ((aside - w).max(-margin), w, 44.)
    }

    /// The handle's left edge relative to the block (tables aside).
    fn handle_dx(&self, id: BlockId, add: bool) -> f32 {
        let mut dx = if add { -34. } else { -48. };
        // Foldable blocks leave room for the fold arrow between handle and text.
        if self.core.can_fold(id) {
            dx -= 14.;
        }
        // A quote's own children put theirs where the quote's would be.
        if matches!(
            self.core.parent_of(id).map(|p| &p.kind),
            Some(BlockKind::Quote)
        ) {
            dx -= 14.;
        }
        dx
    }

    fn is_empty_line(&self, id: BlockId) -> bool {
        self.core.block(id).is_some_and(|b| {
            matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
        })
    }

    /// The note has the keys, or has lent them to one of its menus.
    pub(crate) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        crate::design::focus::holder(window, cx).as_ref() == Some(&self.focus)
    }

    /// `p` is one of the note's menus, and owns the keys while it is open (`Popover::keyboard`).
    /// Dismissed (Esc, the keys gone elsewhere), it closes: the menu it was made for, not one that
    /// has taken its place.
    pub(super) fn owned(&self, p: Popover, cx: &Context<Self>) -> Popover {
        let editor = cx.entity().downgrade();
        let was = self.menu.as_ref().map(std::mem::discriminant);
        p.keyboard(move |_, cx| {
            let _ = editor.update(cx, |e, cx| {
                if e.menu.as_ref().map(std::mem::discriminant) != was {
                    return;
                }
                // the handle's block menu selected the block: it goes with the menu (QA 54 G)
                if matches!(e.menu, Some(Menu::Block { .. })) {
                    e.core.clear_block_sel();
                }
                e.close_menu(cx);
            });
        })
    }

    /// `p` hangs off the open menu: dismissed (← or Esc), only it goes.
    pub(super) fn owned_sub(&self, p: Popover, cx: &Context<Self>) -> Popover {
        let editor = cx.entity().downgrade();
        p.keyboard(move |_, cx| {
            let _ = editor.update(cx, |e, cx| {
                match &mut e.menu {
                    Some(Menu::Ctx { sub, .. }) => *sub = None,
                    Some(Menu::Block { sub, .. }) => *sub = None,
                    _ => {}
                }
                cx.notify();
            });
        })
    }

    /// A menu drawn as its own thing (a list with its own cursor, not menu rows): it owns the
    /// keys all the same, and walks itself with them.
    pub(super) fn owned_list(&self, el: impl IntoElement, cx: &Context<Self>) -> Popover {
        let editor = cx.entity().downgrade();
        self.owned(Popover::new("ed-list").bare().child(el), cx)
            .handles(move |stroke, window, cx| {
                editor
                    .update(cx, |e, cx| e.list_stroke(stroke, window, cx))
                    .unwrap_or(false)
            })
    }

    pub(super) fn render_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.probes.borrow_mut().clear();
        self.callout_zone.borrow_mut().clear();
        // An overlay above the page (drawer, Settings, sheet, dialog, menu) takes the hit-testing
        // and paints after everything: no floating layer of the editor exists while it is open.
        if self.covered {
            return Vec::new();
        }
        let mut out = vec![];
        if self.read_only {
            // Only the right-click menu's 复制 / 全选.
            if let Some(Menu::Ctx {
                pos,
                kind: kind @ CtxKind::ReadOnly { .. },
                sub,
            }) = self.menu.clone()
            {
                out.extend(self.ctx_menu(pos, kind, sub, cx));
            }
            return out;
        }
        // a menu that just closed is built once more from what it was and fades out over `--dur-exit`
        // (design/motion.md, "Slash menu and menus"); it takes no input on the way
        let leaving =
            crate::design::motion::presence("ed-menu", 0, self.menu.is_some(), window).leaving();
        if self.menu.is_some() {
            if self.menu_last != self.menu {
                self.menu_last = self.menu.clone();
            }
        } else if leaving.is_none() {
            self.menu_last = None;
        }
        let ghost = leaving.and_then(|p| self.menu_last.clone().map(|m| (m, p)));
        let shown = match &ghost {
            Some((m, _)) => Some(m.clone()),
            None => self.menu.clone(),
        };
        if ghost.is_some() {
            self.menu = shown.clone();
        }
        let menu_el =
            crate::design::menu::while_leaving(ghost.as_ref().map(|g| g.1), || match shown {
                Some(Menu::Ctx { pos, kind, sub }) => self.ctx_menu(pos, kind, sub, cx),
                Some(Menu::OrderedNumber {
                    block,
                    pos,
                    edit,
                    depth,
                }) => self.ordered_number_menu(block, pos, edit, depth, cx),
                Some(Menu::Block { block, sub }) => self.block_menu(block, sub, cx),
                Some(Menu::Link {
                    block,
                    range,
                    only_link,
                }) => self.link_panel(block, range, only_link, window, cx),
                Some(Menu::Equation { block, offset }) => {
                    self.equation_editor(block, offset, window, cx)
                }
                Some(Menu::Lang { block, selected }) => self.lang_menu(block, selected, window, cx),
                Some(Menu::Emoji { target, selected }) => {
                    self.emoji_picker(target, selected, window, cx)
                }
                Some(Menu::Button { block, offset }) => {
                    self.button_panel(block, offset, window, cx)
                }
                Some(Menu::Reminder { block, offset }) => {
                    self.reminder_popover(block, offset, window, cx)
                }
                Some(Menu::Clash { ordinal, selected }) => {
                    self.clash_menu(ordinal, selected, window, cx)
                }
                _ => None,
            });
        if ghost.is_some() {
            self.menu = None;
        }
        out.extend(menu_el);
        // After the handle menu: 在下方添加's panel sits on top of it.
        out.extend(self.slash_menu(window, cx));
        out.extend(self.mention_panel(window, cx));
        out.extend(self.callout_bar(cx));
        if let Some(t) = self.toolbar(window, cx) {
            out.push(t);
        }
        out.extend(self.table_toolbar(window, cx));
        out.extend(self.image_toolbar(window, cx));
        out.extend(self.file_toolbar(window, cx));
        out.extend(self.link_card(window, cx));
        out.extend(self.button_layers(window, cx));
        out.extend(self.reminder_layers(window, cx));
        out.extend(self.countdown_overlays(window, cx));
        out
    }

    /// The shell reports whether an overlay is above the page this frame. When it opens, any
    /// floating layer still open closes, and while it is open [`Self::render_overlays`] draws
    /// nothing. The editor's menus and bars are deferred draws, painted after the whole element
    /// tree (vendor/gpui, `paint_deferred_draws`), so the overlay itself cannot cover them; the
    /// layers must not exist. A cached editor keeps its last deferred draws
    /// (`rendered_frame.deferred_draws`), hence the re-render when the flag changes. The page's
    /// own paint (text, caret, handle) is not deferred and the overlay covers it as it covers any
    /// other page content.
    pub(crate) fn set_covered(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.covered == on {
            return;
        }
        self.covered = on;
        if on {
            self.gap_hover = None;
            self.menu = None;
            self.menu_last = None;
            self.slash = None;
            self.mention = None;
            self.selecting = None;
            self.drop_reminder_panel();
        }
        cx.notify();
    }

    // ---- handle

    /// The block that shows the handle this frame.
    pub(super) fn handle_block(&self) -> Option<BlockId> {
        if self.read_only
            || self.selecting.is_some()
            || self.slash.is_some()
            || self.block_drag.as_ref().is_some_and(|d| d.started)
            || self.text_drag_is_moving()
        {
            return None;
        }
        match &self.menu {
            // A right-click menu brings no handle: the pointer is not there
            // to drag anything.
            Some(Menu::Ctx { .. }) => None,
            Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) => Some(*block),
            _ => self.hover.filter(|_| !self.typing),
        }
    }

    /// The handle, laid out together with its block (not from last frame's
    /// bounds) so it never lags behind when the block changes height.
    /// `first_line` is the height of the block's first line box.
    pub(super) fn handle(
        &self,
        id: BlockId,
        first_line: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = self.core.kind_of(id)?.clone();
        let add = self.is_empty_line(id);
        let touch = crate::delu_mobile::touch_density();
        let (left, w, h) = self.handle_box(id, add);
        // Tables put the handle on the row of column dots above the grid.
        let top = if matches!(kind, BlockKind::Table(_)) {
            -TABLE_HANDLE_DY - (h - HANDLE_H) / 2.
        } else {
            (first_line - h) / 2.
        };
        let active = matches!(&self.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
        // design::toolbar::block_handle: an outline ButtonGroup
        // Delupad: a bare "+" and grip (design/mockup.html, "Slash menu and block drag").
        let tone = crate::delu_palette::ink(if active {
            crate::delu_theme::Token::Ink
        } else {
            crate::delu_theme::Token::Ink3
        });
        let el = div()
            .id(("handle", id.0))
            .debug_selector(|| "block-handle".into())
            .aria_label(if add { "Add a block" } else { "Block menu" })
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .w(px(w))
            .h(px(h))
            .cursor(if add {
                CursorStyle::Arrow
            } else {
                CursorStyle::OpenHand
            })
            // under a finger one mark: the "+" of an empty line, else the grip, whose menu
            // has "Add below"
            .map(|d| match (touch, add) {
                (true, true) => d.child(crate::design::icon("plus", 20., tone)),
                (true, false) => d.child(crate::design::icon("delu-grip", 20., tone)),
                (false, _) => d
                    .child(crate::design::icon("plus", 14., tone))
                    .when(!add, |d| {
                        d.child(crate::design::icon("delu-grip", 14., tone))
                    }),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if !add {
                        e.press_handle(id, ev.position);
                    }
                    let open = match &e.menu {
                        Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) => {
                            *block == id
                        }
                        _ => false,
                    };
                    if open {
                        e.menu = None;
                        e.core.clear_block_sel();
                        cx.notify();
                    } else {
                        e.open_block_menu(id, add, cx);
                    }
                }),
            );
        // the plus opens the add menu, the grip the block menu (and drags)
        let plus = (!add && !touch).then(|| {
            div()
                .id(("handle-plus", id.0))
                .aria_label("Add a block")
                .absolute()
                .top_0()
                .left_0()
                .w(px(21.))
                .h(px(26.))
                .cursor_pointer()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        e.open_block_menu(id, true, cx);
                    }),
                )
        });
        // Part of the page, in its mask and its stacking: what floats over the note (the outline,
        // the bars, a drawer) covers it, and a block scrolled under the top bar takes it along.
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .child(div().relative().child(el).children(plus))
                .into_any_element(),
        )
    }

    // ---- slash / add menu

    /// The menu, plus the size picker when one is open.
    fn slash_menu(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        self.slash_menu_into(window, cx, &mut out);
        out
    }

    fn slash_menu_into(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        out: &mut Vec<AnyElement>,
    ) -> Option<()> {
        // `beside`: the handle menu's 在下方添加 row (its top-left in window
        // coordinates); the panel opens right next to the menu.
        let (anchor_top, anchor_bottom, selected, beside) = match (&self.slash, &self.menu) {
            (Some(s), _) => {
                let (p, lh) = self.point_of(Pos::new(s.block, s.trigger))?;
                (p, point(p.x, p.y + lh), s.selected, None)
            }
            (None, Some(Menu::Add { block, selected })) => {
                let r = self.handle_rect(*block, true)?;
                (
                    point(r.right() + px(4.), r.top()),
                    point(r.right() + px(4.), r.top()),
                    *selected,
                    None,
                )
            }
            (
                None,
                Some(Menu::Block {
                    block,
                    sub: Some(BlockSub::Add(selected)),
                }),
            ) => {
                let r = self.handle_rect(*block, false)?;
                let p = point(
                    r.left() + px(MENU_W),
                    r.bottom() + px(4. + self.block_menu_add_y(*block)),
                );
                (p, p, *selected, Some(p))
            }
            _ => return None,
        };
        let results = self.slash_results();
        use crate::delu_theme::Token;
        let ink = |t: Token| crate::delu_palette::ink(t);
        let hover_sel = |n: usize| {
            crate::design::sub_move(cx.listener(
                move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                    let cur = match (&mut e.slash, &mut e.menu) {
                        (Some(s), _) => &mut s.selected,
                        (None, Some(Menu::Add { selected, .. })) => selected,
                        (
                            None,
                            Some(Menu::Block {
                                sub: Some(BlockSub::Add(selected)),
                                ..
                            }),
                        ) => selected,
                        _ => return,
                    };
                    if *cur != n {
                        *cur = n;
                        cx.notify();
                    }
                },
            ))
        };
        let run = |kind: menus::SlashKind| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.run_slash(kind, window, cx);
            })
        };
        // Touch density (design/mockup-mobile.html): the phone docks the list over the keyboard
        // toolbar, tablets open a 340 px popover with 44 px rows; both show 30 px tiles.
        let env = crate::delu_mobile::env(cx);
        let touch = crate::delu_mobile::touch_targets() && self.slash.is_some();
        let phone = touch && env.layout == crate::delu_mobile::Layout::Compact;
        let (slash_w, row_h, tile_w, tile_h, label_px, md_px, sec_px) = if touch {
            (
                if phone { env.size.0 } else { 340. },
                44.,
                30.,
                30.,
                15.5,
                12.5,
                13.,
            )
        } else {
            (SLASH_W, 32., 24., 22., 13.5, 11.5, 12.)
        };
        // the bottom of what the menu may use: over the keyboard toolbar on touch layouts
        let content = crate::window_frame::content(window);
        let vh_full = f32::from(content.bottom());
        let limit = if touch {
            f32::from(content.top()) + env.size.1
                - env.keyboard.max(env.safe.bottom)
                - if env.keyboard > 0. {
                    crate::delu_mobile::toolbar::HEIGHT
                } else {
                    0.
                }
        } else {
            vh_full
        };
        let max_h = if phone {
            PHONE_SLASH_H
        } else if touch {
            (limit - f32::from(anchor_bottom.y) - 8. - 56.).clamp(180., 520.)
        } else {
            SLASH_MAX_H
        };
        let lane = self.slash_bar.room(PAD);
        // design/mockup.html .menu: 312 wide, 6 padding, 13.5 text, rows 32 high.
        let mut list = self.slash_bar.make_room(
            div()
                .id("slash-list")
                .w(px(slash_w - 2.))
                .max_h(px(max_h))
                .overflow_y_scroll()
                .track_scroll(&self.slash_scroll)
                .p(px(6.))
                .flex()
                .flex_col(),
            PAD,
        );
        let mut last = usize::MAX;
        // the whole list is showing: this is the opening, not a filter
        let fresh = results.len() >= menus::DELU_SLASH.len();
        for (n, i) in results.iter().enumerate() {
            let kind = SLASH_ITEMS[*i].kind;
            let Some(row) = menus::delu_row(kind) else {
                continue;
            };
            if row.section != last {
                last = row.section;
                let title = ["Basic", "Rich"][row.section];
                list = list.child(
                    div()
                        .flex_none()
                        .px(px(8.))
                        .pt(px(if phone {
                            4.
                        } else if touch {
                            10.
                        } else {
                            8.
                        }))
                        .pb(px(4.))
                        .text_size(px(sec_px))
                        .line_height(px(16.8))
                        .font_weight(FontWeight(650.))
                        .text_color(ink(Token::Ink3))
                        .child(title),
                );
            }
            let tile = div()
                .flex_none()
                .w(px(tile_w))
                .h(px(tile_h))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(if touch { 8. } else { 4. }))
                .border_1()
                .border_color(ink(Token::Rule))
                .bg(ink(Token::Paper))
                .text_size(px(if touch { 12.5 } else { 11. }))
                .font_weight(FontWeight(750.))
                .text_color(ink(Token::Ink2));
            // Shapes the font may not have: drawn, in the tile's ink.
            let shape = |w: f32, fill: bool| {
                let b = div()
                    .size(px(w))
                    .rounded(px(1.5))
                    .border_1()
                    .border_color(ink(Token::Ink2));
                if fill {
                    b.flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(3.5)).bg(ink(Token::Ink2)))
                } else {
                    b
                }
            };
            let tile = match kind {
                menus::SlashKind::Todo => tile.child(shape(8., false)),
                menus::SlashKind::Image => tile.child(shape(10., true)),
                menus::SlashKind::Toggle => {
                    tile.child(crate::design::icon("delu-tri", 14., ink(Token::Ink2)))
                }
                _ => tile.child(row.tile),
            };
            let row_el = div()
                .id(("slash", n))
                .role(Role::MenuItem)
                .aria_label(row.label)
                .flex_none()
                .h(px(row_h))
                .px(px(if touch { 10. } else { 8. }))
                .gap(px(if touch { 11. } else { 10. }))
                .flex()
                .items_center()
                .rounded(px(if touch { 8. } else { 6. }))
                .when(n == selected, |d| d.bg(ink(Token::Paper3)))
                .child(
                    div()
                        .flex_none()
                        .w(px(if touch { tile_w } else { 26. }))
                        .child(tile),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(label_px))
                        .font_weight(FontWeight(400.))
                        .text_color(ink(Token::Ink))
                        .child(row.label),
                )
                .child(
                    div()
                        .font_family(crate::theme::MONO_FONT)
                        .font_weight(FontWeight(400.))
                        .text_size(px(md_px))
                        .text_color(ink(Token::Ink3))
                        .child(row.md),
                )
                .on_mouse_move(hover_sel(n))
                .on_mouse_down(MouseButton::Left, run(kind));
            // the rows fade in 4 px down, 30 ms apart, once per opening; typing only replaces them
            // (design/motion.md, "Palette and search", "Slash menu and menus")
            let arriving = crate::design::motion::arrive(("slash-row-arrive", n), row_el)
                .from(0., -crate::design::motion::SHIFT_S)
                .over(if fresh {
                    crate::design::motion::SHORT
                } else {
                    std::time::Duration::ZERO
                });
            list = list.child(if fresh {
                arriving.staggered(n)
            } else {
                arriving
            });
        }
        if results.is_empty() {
            list = list.child(
                div()
                    .flex_none()
                    .h(px(40.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .text_size(px(13.5))
                    .text_color(ink(Token::Ink3))
                    .child("No block matches"),
            );
        }
        let content_h = row_h * results.len() as f32 + 2. * 28.8 + 12.;
        let view_h = content_h.min(max_h) + 16.;
        let vh = limit;
        let thumb = self.slash_bar.render(&self.slash_scroll);
        let menu = div()
            .id("slash-menu")
            .relative()
            .w(px(slash_w + lane))
            .overflow_hidden()
            .when(!phone, |d| {
                d.rounded(px(10.))
                    .border_1()
                    .border_color(ink(Token::Rule2))
                    .shadow(crate::delu_palette::pop_shadow())
            })
            .when(phone, |d| d.border_t_1().border_color(ink(Token::Rule2)))
            .bg(ink(Token::Raised))
            .font_family(crate::theme::UI_FONT)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .child(list)
            .child(thumb)
            .when(!phone, |d| d);
        // it drops 4 px away from its anchor as it fades in, once per opening
        let above = !phone && beside.is_none() && vh - f32::from(anchor_bottom.y) < 240.;
        let menu = crate::design::motion::arrive("slash-menu-arrive", menu)
            .from(
                0.,
                if above {
                    crate::design::motion::SHIFT_S
                } else {
                    -crate::design::motion::SHIFT_S
                },
            )
            .spring(0.72)
            .over(crate::design::motion::MEDIUM);
        let el = div().relative().child(menu);
        // The "+" panel is a menu of its own. Typed "/", the list completes what is typed in the
        // note, which keeps the keys; "Add below" hangs off the handle's menu, which has them.
        let el = match &self.menu {
            Some(Menu::Add { .. }) if self.slash.is_none() => {
                self.owned_list(el, cx).into_any_element()
            }
            _ => el.into_any_element(),
        };
        out.push(if phone {
            // docked: its bottom edge on the top of the keyboard toolbar (or the home indicator)
            let top = env.size.1
                - env.keyboard.max(env.safe.bottom)
                - if env.keyboard > 0. {
                    crate::delu_mobile::toolbar::HEIGHT
                } else {
                    0.
                }
                - PHONE_SLASH_H
                - 1.;
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(self.rel(crate::window_frame::at(window, 0., top)))
                            .anchor(Anchor::TopLeft)
                            .child(el),
                    )
                    .with_priority(1),
                )
                .into_any_element()
        } else if let Some(p) = beside {
            // The panel's padding lines up with the row's top, inside the window; right next to the
            // block menu, or on its left when the right has no room.
            let top = (f32::from(p.y) - PAD)
                .min(vh - 8. - view_h)
                .max(f32::from(content.top()) + 8.);
            at_beside(
                Bounds::new(
                    self.rel(point(p.x - px(MENU_W), px(top))),
                    size(px(MENU_W), px(0.)),
                ),
                0.,
                el,
            )
        } else if vh - f32::from(anchor_bottom.y) < 240. {
            at(self.rel(anchor_top), Anchor::BottomLeft, el)
        } else {
            // The menu hangs right off the line box, no gap.
            at(self.rel(anchor_bottom), Anchor::TopLeft, el)
        });
        Some(())
    }

    /// A clash pair's label menu (mockup-sync-clash frames 2/5): a floating
    /// popover under the label on desktop; on phone widths a bottom sheet
    /// over a flat scrim quoting the other version. Rows emit
    /// `EditorEvent::ClashAction` through `clash_menu_choose`.
    fn clash_menu(
        &self,
        ordinal: usize,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use super::view::{ClashChoice, Deleted};
        let ink = crate::delu_theme::color(crate::delu_theme::Token::Ink);
        let ink2 = crate::delu_theme::color(crate::delu_theme::Token::Ink2);
        let ink3 = crate::delu_theme::color(crate::delu_theme::Token::Ink3);
        let rule = crate::delu_theme::color(crate::delu_theme::Token::Rule);
        let rule2 = crate::delu_theme::color(crate::delu_theme::Token::Rule2);
        let pair = self.clash_info.pair(ordinal);
        let deleted = pair.deleted();
        let (stays, sheet_stays) = other_stays(pair.device());
        // Where whose is not known, a row is told apart by the words it keeps.
        let (first, second) = if pair.known() {
            Default::default()
        } else {
            (first_words(&pair.versions.0), first_words(&pair.versions.1))
        };
        // (choice, title, the menu's line, the sheet's line, test selector)
        let rows: Vec<(ClashChoice, &str, &str, &str, &str)> = pair
            .choices()
            .iter()
            .map(|&choice| {
                let (title, sub, phone_sub, dbg) = match (choice, deleted) {
                    (ClashChoice::KeepMine, Some(Deleted::Here)) => (
                        "Leave it out",
                        "stays deleted",
                        "It stays deleted; the other goes to History",
                        "clash-keep-mine",
                    ),
                    (ClashChoice::KeepMine, _) => (
                        "Keep mine",
                        "your words stay",
                        "Your words stay; the other goes to History",
                        "clash-keep-mine",
                    ),
                    (ClashChoice::UseThisOne, Some(Deleted::Here)) => (
                        "Use this one",
                        "it comes back",
                        "It comes back",
                        "clash-use-this-one",
                    ),
                    (ClashChoice::UseThisOne, Some(Deleted::There)) => (
                        "Delete it",
                        "deleted here too",
                        "It is deleted here too; yours goes to History",
                        "clash-use-this-one",
                    ),
                    (ClashChoice::UseThisOne, None) => (
                        "Use this one",
                        stays.as_str(),
                        sheet_stays.as_str(),
                        "clash-use-this-one",
                    ),
                    (ClashChoice::KeepFirst, _) => (
                        "Keep the first",
                        first.as_str(),
                        first.as_str(),
                        "clash-keep-first",
                    ),
                    (ClashChoice::KeepSecond, _) => (
                        "Keep the second",
                        second.as_str(),
                        second.as_str(),
                        "clash-keep-second",
                    ),
                    (ClashChoice::KeepBoth, _) => (
                        "Keep both",
                        "both stay",
                        "Both versions stay, one after the other",
                        "clash-keep-both",
                    ),
                    (ClashChoice::Review, _) => (
                        "Review…",
                        "pick words and sentences",
                        "Pick words and sentences from both",
                        "clash-review",
                    ),
                };
                (choice, title, sub, phone_sub, dbg)
            })
            .collect();
        let act = |choice: ClashChoice| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.clash_menu_choose(ordinal, choice, cx);
            })
        };
        let make_close = || {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = None;
                cx.notify();
            })
        };
        if self.phone {
            // The sheet names the other version and shows it; where whose is not known there
            // is no other one.
            let (heading, rel, quote) = if pair.known() {
                (
                    format!("Also from {}", pair.device()),
                    pair.rel.clone(),
                    pair.other_text().to_owned(),
                )
            } else {
                (pair.label(), String::new(), String::new())
            };
            let mut sheet = div()
                .flex()
                .flex_col()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .bg(crate::delu_theme::color(crate::delu_theme::Token::Raised))
                .border_t_1()
                .border_color(rule2)
                .rounded_t(px(22.))
                .round_window_bottom()
                .px(px(20.))
                .pt(px(10.))
                .pb(px(18.))
                .child(
                    div().flex().justify_center().w_full().child(
                        div()
                            .w(px(36.))
                            .h(px(5.))
                            .rounded(px(3.))
                            .bg(rule2)
                            .mb(px(12.)),
                    ),
                )
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(gpui::FontWeight(700.))
                        .text_color(ink)
                        .child(heading),
                );
            if !rel.is_empty() {
                sheet = sheet.child(
                    div()
                        .mt(px(2.))
                        .text_size(px(12.5))
                        .text_color(ink3)
                        .child(rel),
                );
            }
            if !quote.is_empty() {
                sheet = sheet.child(
                    div()
                        .mt(px(12.))
                        .pl(px(14.))
                        .border_l_2()
                        .border_color(rule2)
                        .font_family(crate::editor_theme::body_font())
                        .text_size(px(17.))
                        .line_height(px(25.))
                        .text_color(ink2)
                        .child(quote),
                );
            }
            let mut rows_el = div().flex().flex_col().mt(px(8.)).w_full();
            for (idx, (choice, title, _sub, phone_sub, dbg)) in rows.iter().enumerate() {
                let dbg = *dbg;
                rows_el = rows_el.child(
                    div()
                        .id(("clash-sheet-row", idx))
                        .role(Role::Button)
                        .debug_selector(move || dbg.to_string())
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .w_full()
                        .min_h(px(56.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(rule)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, act(*choice))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(15.5))
                                        .font_weight(gpui::FontWeight(650.))
                                        .text_color(ink)
                                        .child(title.to_string()),
                                )
                                .child(
                                    div()
                                        .mt(px(1.))
                                        .text_size(px(12.5))
                                        .text_color(ink3)
                                        .truncate()
                                        .child(phone_sub.to_string()),
                                ),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex_none()
                                .child(icon("chevron-right", 18., ink3)),
                        ),
                );
            }
            sheet = sheet.child(rows_el).child(
                div()
                    .id("clash-sheet-cancel")
                    .role(Role::Button)
                    .debug_selector(|| "clash-cancel".to_string())
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .min_h(px(48.))
                    .mt(px(8.))
                    .border_1()
                    .border_color(rule2)
                    .rounded(px(10.))
                    .bg(crate::delu_theme::color(crate::delu_theme::Token::Paper))
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight(600.))
                    .text_color(ink2)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, make_close())
                    .child("Cancel"),
            );
            let painted = self.clash_sheet.clone();
            let sheet = sheet.debug_selector(|| "clash-sheet".into()).child(
                canvas(
                    move |b, window, _| {
                        let now = Some((ordinal, b.top()));
                        if painted.replace(now) != now {
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
            let el = div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(ink.opacity(0.28))
                        .on_mouse_down(MouseButton::Left, make_close()),
                )
                .child(sheet);
            return Some(self.owned_list(el, cx).into_any_element());
        }
        let rect = self.clash_bounds.borrow().get(&ordinal).copied()?;
        let content = crate::window_frame::content(window);
        let vw = f32::from(content.right());
        let lx = (f32::from(rect.left()) - 2.).min((vw - 260.).max(8.));
        // Below the pair where the menu fits there, so it covers neither version.
        let tall = px(rows.len() as f32 * 38. + 23.);
        let top = self
            .clash_block_of(ordinal)
            .and_then(|id| self.block_bounds.borrow().get(&id).copied())
            .map(|pair| pair.bottom() + px(super::clash::RING_OUT + 4.))
            .filter(|top| *top + tall <= content.bottom() - px(8.))
            .unwrap_or_else(|| rect.bottom() + px(6.));
        let hover = |idx: usize| {
            cx.listener(move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                if let Some(Menu::Clash { selected: s, .. }) = &mut e.menu
                    && *s != idx
                {
                    *s = idx;
                    cx.notify();
                }
            })
        };
        let mut m = Popover::new("clash-menu")
            .menu()
            .w(px(252.))
            .role(Role::Menu);
        for (idx, (choice, title, sub, _phone_sub, dbg)) in rows.iter().enumerate() {
            if *choice == ClashChoice::Review {
                m = m.child(div().h(px(1.)).bg(rule).mx(px(10.)).my(px(5.)));
            }
            let dbg = *dbg;
            m = m.child(
                div()
                    .id(("clash-menu-row", idx))
                    .debug_selector(move || dbg.to_string())
                    .role(Role::MenuItem)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .w_full()
                    .min_h(px(38.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .when(idx == selected, |d| {
                        d.bg(crate::delu_theme::color(crate::delu_theme::Token::Paper3))
                    })
                    .cursor_pointer()
                    .on_mouse_move(hover(idx))
                    .on_mouse_down(MouseButton::Left, act(*choice))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight(600.))
                            .text_color(ink)
                            .child(title.to_string()),
                    )
                    .when(!sub.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_right()
                                .text_size(px(11.5))
                                .text_color(ink3)
                                .truncate()
                                .child(sub.to_string()),
                        )
                    }),
            );
        }
        let el = div()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m);
        Some(at(
            self.rel(point(px(lx), top)),
            Anchor::TopLeft,
            self.owned_list(el, cx),
        ))
    }

    // ---- block menu

    fn block_menu(
        &self,
        block: BlockId,
        sub: Option<BlockSub>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let r = self.handle_rect(block, false)?;
        let b = self.core.block(block)?;
        let kind = b.kind.clone();
        if let BlockKind::Table(t) = &kind {
            return self.table_block_menu(block, (t.header_rows > 0, t.header_col), sub, r, cx);
        }
        let shape = menus::MenuShape::of(&kind);
        let act = |a: BlockAct| {
            cx.listener(move |e: &mut Editor, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                e.block_menu_action(block, a.clone(), window, cx);
            })
        };
        let set_sub = |s: Option<BlockSub>| {
            crate::design::sub_move(cx.listener(
                move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                    if let Some(Menu::Block { sub, .. }) = &mut e.menu
                        && *sub != s
                    {
                        *sub = s;
                        cx.notify();
                    }
                },
            ))
        };
        let mut m = self
            .owned(Popover::new("block-menu"), cx)
            .menu()
            .w(px(MENU_W));
        // A Markdown table cell keeps only inline text: nothing to turn into there.
        let turn = if self.can_turn(block) {
            menus::visible_turn_items(shape, self.markdown)
        } else {
            Vec::new()
        };
        if !turn.is_empty() {
            // A callout's grid shows what its content is, next to 高亮块 itself.
            let current = |k: &BlockKind| match &kind {
                BlockKind::Callout { .. } if !matches!(k, BlockKind::Callout { .. }) => {
                    !b.children.is_empty()
                        && b.children.iter().all(|c| menus::same_kind(&c.kind, k))
                }
                _ => menus::same_kind(&kind, k),
            };
            let mut grid = div()
                .flex()
                .flex_wrap()
                .gap_x(px(12.5))
                .gap_y(px(12.))
                .px(px(12.))
                .py(px(4.));
            for (i, it) in turn.iter().enumerate() {
                let k = (it.kind)();
                let active = current(&k);
                let (tip, keys, md) = (
                    it.tip,
                    it.keys.map(|k| crate::shortcuts::hint(it.action, k)),
                    it.md,
                );
                grid = grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            tool(("turn", i), it.icon, active)
                                .tip_md(tip, keys, md)
                                .on_click(act(BlockAct::Turn(k))),
                        )
                        .when_some(keys, |d, keys| {
                            d.child(
                                div()
                                    .text_size(px(10.5))
                                    .line_height(px(12.))
                                    .font_family(crate::theme::MONO_FONT)
                                    .text_color(Theme::text_caption())
                                    .child(keys.to_string()),
                            )
                        }),
                );
            }
            m = m
                .child(grid)
                .child(separator_h().on_mouse_move(set_sub(None)));
        }
        // Grid: 2 rows of 24 tile + 2 + 12 key cap, 12 gap, 4+4 padding,
        // then a separator.
        let indent_y = PAD
            + if turn.is_empty() {
                0.
            } else {
                4. + (24. + 2. + 12.) * 2. + 12. + 4. + SEP_H
            };
        // Text blocks get 缩进和对齐 and 颜色; the rest only indent.
        let (indent_icon, indent_label) = if shape == menus::MenuShape::Text && !self.markdown {
            ("indent-align", crate::settings::text("缩进和对齐"))
        } else {
            ("indent-increase", crate::settings::text("缩进"))
        };
        m = m.child(
            row(
                "bm-indent",
                indent_icon,
                indent_label,
                true,
                sub == Some(BlockSub::Indent),
            )
            .on_mouse_move(set_sub(Some(BlockSub::Indent)))
            .opens(opens_sub(BlockSub::Indent, cx)),
        );
        let colorable = shape == menus::MenuShape::Text && !self.markdown;
        if colorable {
            m = m.child(
                row(
                    "bm-color",
                    "palette",
                    crate::settings::text("颜色"),
                    true,
                    sub == Some(BlockSub::Color),
                )
                .on_mouse_move(set_sub(Some(BlockSub::Color)))
                .opens(opens_sub(BlockSub::Color, cx)),
            );
        }
        let adding = matches!(sub, Some(BlockSub::Add(_)));
        m = m
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(
                row(
                    "bm-cut",
                    "scissors",
                    crate::settings::text("剪切"),
                    false,
                    false,
                )
                .on_mouse_move(set_sub(None))
                .on_click(act(BlockAct::Cut)),
            )
            .child(
                row(
                    "bm-copy",
                    "copy",
                    crate::settings::text("复制"),
                    false,
                    false,
                )
                .on_mouse_move(set_sub(None))
                .on_click(act(BlockAct::Copy)),
            )
            .child(
                row(
                    "bm-del",
                    "trash-2",
                    crate::settings::text("删除"),
                    false,
                    false,
                )
                .on_mouse_move(set_sub(None))
                .on_click(act(BlockAct::Delete)),
            )
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(add_below_row(adding, cx));
        let color_y = indent_y + row_h();
        let sub_el: Option<AnyElement> = match sub {
            Some(BlockSub::Indent) => {
                // Order: the three alignments, a divider, then indent /
                // outdent. Shortcuts show as tooltips on the right; indent items
                // are greyed out when they wouldn't apply.
                let align = b.align;
                let can_in = self.core.can_indent(block);
                let can_out = self.core.can_outdent(block);
                let align_row = |id: &'static str,
                                 ic: &'static str,
                                 label: &'static str,
                                 keys: &'static str,
                                 a: Align| {
                    row(id, ic, label, false, false)
                        .checked(align == a)
                        .tip_right(label, Some(keys))
                        .on_click(act(BlockAct::Align(a)))
                };
                let indent_row = |id: &'static str,
                                  ic: &'static str,
                                  label: &'static str,
                                  keys: Option<&'static str>,
                                  enabled: bool,
                                  a: BlockAct| {
                    if enabled {
                        let r = row(id, ic, label, false, false).on_click(act(a));
                        match keys {
                            Some(k) => r.tip_right(label, Some(k)),
                            None => r,
                        }
                    } else {
                        row_off(id, ic, label)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    }
                };
                Some(crate::design::beside_in(
                    MENU_W,
                    indent_y - PAD,
                    4.,
                    self.owned_sub(Popover::new("bm-indent-sub"), cx)
                        .menu()
                        .submenu()
                        .w(px(MENU_W))
                        .when(shape == menus::MenuShape::Text && !self.markdown, |d| {
                            d.child(align_row(
                                "al-l",
                                "align-left",
                                crate::settings::text("左对齐"),
                                crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L"),
                                Align::Left,
                            ))
                            .child(align_row(
                                "al-c",
                                "align-center",
                                crate::settings::text("居中对齐"),
                                crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E"),
                                Align::Center,
                            ))
                            .child(align_row(
                                "al-r",
                                "align-right",
                                crate::settings::text("右对齐"),
                                crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R"),
                                Align::Right,
                            ))
                            .child(separator_h())
                        })
                        .child(indent_row(
                            "in-inc",
                            "indent-increase",
                            crate::settings::text("增加缩进"),
                            None,
                            can_in,
                            BlockAct::Indent,
                        ))
                        .child(indent_row(
                            "in-dec",
                            "indent-decrease",
                            crate::settings::text("减少缩进"),
                            Some("Shift + Tab"),
                            can_out,
                            BlockAct::Outdent,
                        )),
                ))
            }
            Some(BlockSub::Color) if colorable => {
                let p = if matches!(kind, BlockKind::Callout { .. }) {
                    self.callout_panel(block, cx).into_any_element()
                } else {
                    self.color_panel(Some(block), cx).into_any_element()
                };
                Some(crate::design::beside_in(
                    MENU_W,
                    color_y - PAD,
                    4.,
                    div()
                        .relative()
                        .child(p)
                        .child(crate::design::submenu_area()),
                ))
            }
            _ => None,
        };
        let el = div()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m)
            .children(sub_el);
        Some(at(
            self.rel(point(r.left(), r.bottom() + px(4.))),
            Anchor::TopLeft,
            el,
        ))
    }

    /// Top of the 在下方添加 row inside the handle menu (mirrors its layout).
    fn block_menu_add_y(&self, block: BlockId) -> f32 {
        let Some(b) = self.core.block(block) else {
            return 0.;
        };
        // 剪切 / 复制 / 删除 sit between two separators.
        let tail = SEP_H + row_h() * 3. + SEP_H;
        if matches!(b.kind, BlockKind::Table(_)) {
            return PAD + row_h() + tail + row_h() * 3. + SEP_H;
        }
        let shape = menus::MenuShape::of(&b.kind);
        let grid = if shape.turn_items().is_empty() {
            0.
        } else {
            4. + 24. * 2. + 12. + 4. + SEP_H
        };
        let color = if shape == menus::MenuShape::Text {
            row_h()
        } else {
            0.
        };
        PAD + grid + row_h() + color + tail
    }

    // ---- color panels

    /// Text / background color panel (230×202) for the selection or selected
    /// blocks. From the handle menu (`block`) the background row is the
    /// block palette instead: pale swatches that fill the whole block.
    fn color_panel(&self, block: Option<BlockId>, cx: &mut Context<Self>) -> Popover {
        let (cur_t, mut cur_b) = self.current_colors();
        if let Some(id) = block {
            cur_b = self.core.block(id).and_then(|b| b.bg.clone());
        }
        let mut fonts = div().flex().justify_between();
        for (i, (name, hex)) in theme::FONT_COLORS.iter().enumerate() {
            let sel = cur_t.as_ref().map(|c| c.0.as_str()) == *name;
            let value = name.map(|n| ColorName(n.to_string()));
            let toggled = if sel && value.is_some() { None } else { value };
            fonts = fonts.child(
                swatch(
                    ("fc", i),
                    colour_name(*name, "text colour"),
                    sel,
                    true,
                    font_swatch(*hex),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.apply_color(Some(toggled.clone()), None, window, cx);
                    }),
                ),
            );
        }
        let mut bgs = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        let (names, fill): (&[Option<&str>], fn(&str) -> Option<Hsla>) = if block.is_some() {
            (&theme::CELL_BG_COLORS, theme::bg_swatch)
        } else {
            (&theme::BG_COLORS, theme::bg_color)
        };
        for (i, name) in names.iter().enumerate() {
            let sel = cur_b.as_ref().map(|c| theme::bg_canon(&c.0)) == *name;
            let value = name.map(|n| ColorName(n.to_string()));
            let toggled = if sel && value.is_some() { None } else { value };
            let inner = match name.and_then(fill) {
                Some(fill) => div().bg(fill),
                None => none_swatch(),
            };
            bgs = bgs.child(
                swatch(
                    ("bc", i),
                    colour_name(*name, "background"),
                    sel,
                    name.is_none(),
                    inner,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        match block {
                            Some(id) => e.set_block_bg(id, toggled.clone(), window, cx),
                            None => e.apply_color(None, Some(toggled.clone()), window, cx),
                        }
                    }),
                ),
            );
        }
        let title = color_title;
        Popover::new("color-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title(crate::settings::text("字体颜色")))
            .child(fonts)
            .child(title(crate::settings::text("背景颜色")))
            .child(bgs)
            .child(
                Button::outline("color-reset")
                    .sized(ButtonSize::Xs)
                    .mt(px(12.))
                    .w_full()
                    .label(crate::settings::text("恢复默认"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            match block {
                                Some(id) => {
                                    e.apply_color(Some(None), None, window, cx);
                                    e.set_block_bg(id, None, window, cx);
                                }
                                None => e.apply_color(Some(None), Some(None), window, cx),
                            }
                        }),
                    ),
            )
    }

    /// Records an overlay's painted bounds into the callout hover zone.
    fn zone_probe(&self) -> impl IntoElement {
        let zone = self.callout_zone.clone();
        canvas(move |b, _, _| zone.borrow_mut().push(b), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }

    /// The callout hover bar: the palette, whose colour panel opens on
    /// hover, centred below it.
    fn callout_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (block, open) = match &self.menu {
            Some(Menu::CalloutColor { block, .. }) => (*block, true),
            None => (self.handle_block()?, false),
            _ => return None,
        };
        let opened = match &self.menu {
            Some(Menu::CalloutColor { opened, .. }) => *opened,
            _ => Opened::Press,
        };
        if !matches!(self.core.kind_of(block), Some(BlockKind::Callout { .. })) {
            return None;
        }
        let b = self.block_rect(block)?;
        let pos = point(
            b.center().x - px(CALLOUT_BAR_W / 2.),
            b.top() - px(9. + CALLOUT_BAR_H),
        );
        let palette = Button::ghost("callout-palette")
            .debug_name("callout-palette")
            .sized(ButtonSize::Sm)
            .editor_icon("palette")
            .has_popup()
            .selected(open)
            .on_hover(cx.listener(move |e, hovered: &bool, _, cx| {
                if *hovered && e.menu.is_none() {
                    e.menu = Some(Menu::CalloutColor {
                        block,
                        section: 0,
                        opened: Opened::Hover,
                    });
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    // a press on the palette the pointer opened keeps it open and gives it the
                    // keys; the next press shuts it
                    e.menu = match &e.menu {
                        Some(Menu::CalloutColor {
                            block: b,
                            section,
                            opened: Opened::Hover,
                        }) if *b == block => Some(Menu::CalloutColor {
                            block,
                            section: *section,
                            opened: Opened::Press,
                        }),
                        Some(Menu::CalloutColor { block: b, .. }) if *b == block => None,
                        _ => Some(Menu::CalloutColor {
                            block,
                            section: 0,
                            opened: Opened::Press,
                        }),
                    };
                    cx.notify();
                }),
            );
        let drop = open.then(|| {
            div()
                .absolute()
                .top(px(CALLOUT_BAR_H + 4.))
                .left(px((CALLOUT_BAR_W - CALLOUT_PANEL_W) / 2.))
                .child(
                    self.owned(self.callout_panel(block, cx).opened(opened), cx)
                        .relative()
                        .child(self.zone_probe()),
                )
        });
        let el = Toolbar::new("callout-bar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(palette)
            .overlay(self.zone_probe())
            .overlays(drop);
        Some(at(self.rel(pos), Anchor::TopLeft, el))
    }

    /// Callout panel: 字体颜色 8 / 边框颜色 8 / 填充颜色 16, 随机, 恢复默认.
    fn callout_panel(&self, block: BlockId, cx: &mut Context<Self>) -> Popover {
        let (cur_bg, cur_border, cur_text) = match self.core.kind_of(block) {
            Some(BlockKind::Callout {
                bg,
                border,
                text_color,
                ..
            }) => (bg.clone(), border.clone(), text_color.clone()),
            _ => (None, None, None),
        };
        let name_eq =
            |c: &Option<ColorName>, n: Option<&str>| c.as_ref().map(|c| c.0.as_str()) == n;
        let mut fonts = div().flex().justify_between();
        for (i, (name, hex)) in theme::FONT_COLORS.iter().enumerate() {
            let sel = name_eq(&cur_text, *name);
            let v = if sel {
                None
            } else {
                name.map(|n| ColorName(n.to_string()))
            };
            fonts = fonts.child(
                swatch(
                    ("cf", i),
                    colour_name(*name, "text colour"),
                    sel,
                    true,
                    font_swatch(*hex),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let v = v.clone();
                        e.set_callout(block, |_, _, t, _| *t = v, window, cx);
                    }),
                ),
            );
        }
        let mut borders = div().flex().justify_between();
        let border_names: [Option<&str>; 8] = [
            None,
            Some("gray"),
            Some("red"),
            Some("orange"),
            Some("yellow"),
            Some("green"),
            Some("blue"),
            Some("purple"),
        ];
        for (i, name) in border_names.iter().enumerate() {
            let sel = name_eq(&cur_border, *name);
            let v = if sel {
                None
            } else {
                name.map(|n| ColorName(n.to_string()))
            };
            let inner = match name.and_then(theme::callout_border_swatch) {
                Some(col) => div().rounded(px(2.)).border_2().border_color(col),
                None => none_swatch(),
            };
            borders = borders.child(
                swatch(
                    ("cb", i),
                    colour_name(*name, "border"),
                    sel,
                    name.is_none(),
                    inner,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let v = v.clone();
                        e.set_callout(block, |_, b, _, _| *b = v, window, cx);
                    }),
                ),
            );
        }
        let mut fills = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        for (i, name) in theme::CALLOUT_BG_COLORS.iter().enumerate() {
            let sel = name_eq(&cur_bg, *name);
            let v = if sel {
                None
            } else {
                name.map(|n| ColorName(n.to_string()))
            };
            let inner = match name.and_then(theme::callout_bg) {
                Some(col) => div().bg(col),
                None => none_swatch(),
            };
            fills = fills.child(
                swatch(
                    ("cg", i),
                    colour_name(*name, "background"),
                    sel,
                    name.is_none(),
                    inner,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let v = v.clone();
                        e.set_callout(block, |bg, _, _, _| *bg = v, window, cx);
                    }),
                ),
            );
        }
        let title = color_title;
        let button = |id: &'static str, label: &'static str| {
            Button::outline(id)
                .sized(ButtonSize::Xs)
                .flex_1()
                .label(crate::settings::label(label))
        };
        Popover::new("callout-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title(crate::settings::tr("字体颜色", "Text color")))
            .child(fonts)
            .child(title(crate::settings::tr("边框颜色", "Border color")))
            .child(borders)
            .child(title(crate::settings::tr("填充颜色", "Fill color")))
            .child(fills)
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("callout-random", crate::settings::tr("随机", "Random"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |e, _, window, cx| {
                                    cx.stop_propagation();
                                    let hue = theme::HUES[menus::random_index(theme::HUES.len())];
                                    e.set_callout(
                                        block,
                                        |bg, b, _, _| {
                                            *bg = Some(ColorName(format!("light-{hue}")));
                                            *b = Some(ColorName(hue.to_string()));
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                    )
                    .child(
                        button("callout-reset", crate::settings::text("恢复默认")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                e.set_callout(
                                    block,
                                    |bg, b, t, _| {
                                        *bg = Some(ColorName("light-orange".into()));
                                        *b = Some(ColorName("orange".into()));
                                        *t = None;
                                    },
                                    window,
                                    cx,
                                );
                            }),
                        ),
                    ),
            )
    }

    /// The LaTeX editor under an equation.
    fn equation_editor(
        &self,
        block: BlockId,
        offset: usize,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let Some(b) = self
            .cache
            .borrow()
            .get(&block)
            .and_then(|l| l.equation_bounds(offset))
        else {
            // Not laid out yet (just inserted): place it next frame.
            window.request_animation_frame();
            return None;
        };
        let focused = self.eq_field.read(cx).is_focused(window);
        let el = Popover::new("equation-editor")
            .w(px(400.))
            .pt(px(16.))
            .px(px(16.))
            .pb(px(8.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child({
                // A long source scrolls (#516): it was cut off at 500 with no way to its end.
                let h = crate::design::scroll::handle("equation-input");
                Textarea::new("equation-input")
                    .focused(focused)
                    .max_h(px(500.))
                    .overflow_y_scroll()
                    .track_scroll(&h)
                    .relative()
                    .flex()
                    // the field keeps its own height (stretched to the box, it had nothing to scroll)
                    .items_start()
                    .child(self.eq_field.clone())
                    .child(crate::design::scroll::bar(
                        "equation-input",
                        &h,
                        crate::design::geo().area_r,
                    ))
            })
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(color::muted_foreground())
                    .child(crate::settings::text("按 ESC 完成输入")),
            );
        Some(at(
            self.rel(point(b.left(), b.bottom() + px(4.))),
            Anchor::TopLeft,
            el,
        ))
    }

    // ---- code language picker

    fn lang_menu(
        &self,
        block: BlockId,
        selected: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let b = self.block_rect(block)?;
        let current = match self.core.kind_of(block) {
            Some(BlockKind::Code { lang, .. }) => lang.clone(),
            _ => String::new(),
        };
        let q = self.lang_field.read(cx).text.clone();
        let langs = menus::filter_languages(&q);
        let lang_scroll = crate::design::scroll::handle("lang-list");
        let mut list = crate::design::scroll::make_room(
            div()
                .id("lang-list")
                .max_h(px(288.))
                .overflow_y_scroll()
                .track_scroll(&lang_scroll)
                .flex()
                .flex_col(),
            "lang-list",
            PAD,
        );
        for (i, l) in langs.iter().enumerate() {
            let l: &'static str = l;
            let is_cur = current.eq_ignore_ascii_case(l);
            list = list.child(
                MenuItem::new(("lang", i))
                    .label(l)
                    .checked(is_cur)
                    .selected(i == selected)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.set_lang(block, l, window, cx);
                        }),
                    ),
            );
        }
        if langs.is_empty() {
            list = list.child(
                div()
                    .h(px(row_h()))
                    .px(px(PAD + 8.))
                    .flex()
                    .items_center()
                    .text_color(color::muted_foreground())
                    .child(crate::settings::text("无匹配结果")),
            );
        }
        let el = self
            .owned(Popover::new("lang-menu"), cx)
            .entry(self.lang_field.read(cx).focus_handle(cx))
            .menu()
            .w(px(240.) + crate::design::scroll::room("lang-list", PAD))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Field::new("lang-search")
                    .sized(FieldSize::Sm)
                    .mx(px(PAD))
                    .mb(px(6.))
                    .child(icon("search", 14., color::muted_foreground()))
                    .child(self.lang_field.clone()),
            )
            .child(list.child(crate::design::scroll::bar("lang-list", &lang_scroll, 0.)));
        // Under the language button, which sits ~267px left of the block's right
        // edge; above it when the list wouldn't fit below.
        let h = px(2. * PAD + 38. + (langs.len().max(1) as f32 * row_h()).min(288.));
        let x = b.right() - px(267.);
        let below = b.top() + px(34.);
        let (pos, corner) = if below + h > crate::window_frame::content(window).bottom() - px(8.)
            && b.top() + px(4.) - h >= px(8.)
        {
            (point(x, b.top() + px(4.)), Anchor::BottomLeft)
        } else {
            (point(x, below), Anchor::TopLeft)
        };
        Some(at(self.rel(pos), corner, el))
    }

    // ---- floating text toolbar

    /// A press outside the page hides the floating bar: a click on the sidebar
    /// or the top bar keeps the editor focused (the root prevents its default),
    /// so it used to leave the bar up over a selection it no longer looked at.
    pub(crate) fn dismiss_floating_toolbar(
        &mut self,
        pos: Point<Pixels>,
        _window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.page.viewport_bounds().contains(&pos) {
            self.toolbar_hidden = true;
            // the handle's block menu selected the block: it goes with the menu
            if matches!(self.menu, Some(Menu::Block { .. })) {
                self.core.clear_block_sel();
            }
            self.menu = None;
            self.drop_reminder_panel();
            cx.notify();
        }
    }

    fn toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Aa's group belongs to the selection it opened on: a collapsed selection or a
        // new first block closes it (and any dropdown it held), whatever path made it.
        if self.tb_format && !self.tb_format_open() {
            self.tb_format = false;
            self.tb_format_block = None;
            // The group's dropdowns go with it: another toolbar's list (a table's) is not its.
            if matches!(
                self.menu,
                Some(Menu::TurnInto | Menu::Align | Menu::Color | Menu::TbMore)
            ) {
                self.menu = None;
            }
        }
        let dropdown = match &self.menu {
            None => None,
            Some(m @ (Menu::TurnInto | Menu::Align | Menu::Color | Menu::TbMore)) => {
                Some(m.clone())
            }
            _ => return None,
        };
        let sel = self.core.sel;
        if self.core.cell_sel.is_some() || self.toolbar_hidden || crate::delu_mobile::touch_selection() /* delu_mobile: the app draws its own bar on touch */ || matches!(self.menu, Some(Menu::Equation { .. })) || self.selecting.is_some() || sel.is_collapsed() || self.core.in_block_mode() || self.slash.is_some()
        {
            return None;
        }
        if !self.has_keys(window, cx) {
            return None;
        }
        let (s, e) = self.core.ordered();
        if s.block == TITLE {
            return None;
        }
        let (sp, _) = self.point_of(s)?;
        let (ep, elh) = self.point_of(e)?;
        let (hp, _) = self.point_of(sel.head)?;
        // The bar is centred on the selection focus and floats 5px
        // above the first line box (below the last one when there is no room),
        // placed by the shared selection-bar placement against this pane: the
        // pane starts under the top bar and ends above the status bar and the
        // Connections panel, so flipping and clamping cannot cover chrome.
        let viewport = self.page.viewport_bounds();
        let pane_left = viewport.left() + px(8.);
        let pane_right = viewport.right() - px(8.);
        // Keep the bar inside the text column: the sidebar is another surface, so a bar centred
        // on words at the paragraph's start must not cover its list. The margin column is part of
        // the reading surface; when the column is narrower than the bar, fall back to the pane
        // but never to the sidebar.
        let g = crate::design::geo();
        let weight = FontWeight::MEDIUM;
        let hl_w = 10.
            + 24.
            + 6.
            + crate::delu_shell::bar_text_w(window, "Highlight", g.text, weight)
            + 10.;
        let note_w =
            10. + 16. + 6. + crate::delu_shell::bar_text_w(window, "Note", g.text, weight) + 10.;
        let copy_w =
            10. + 16. + 6. + crate::delu_shell::bar_text_w(window, "Copy", g.text, weight) + 10.;
        let aa_w =
            10. + crate::delu_shell::bar_text_w(window, "Aa", g.text, FontWeight::BOLD) + 10.;
        let format_open = self.tb_format_open();
        // A code block takes no formatting, link, highlight or note (the title draws no bar).
        let (from_plain, all_plain) = (self.starts_in_plain_text(), self.in_plain_text());
        let (at_x, tw) = toolbar_layout(&toolbar_widths(
            self.markdown,
            format_open,
            from_plain,
            all_plain,
            hl_w,
            note_w,
            copy_w,
            aa_w,
        ));
        // `hp` and the point-of probes are window coordinates, as is the `at` position below;
        // the column's left is the canvas origin plus the layout's own left margin.
        let origin_x = self.content_origin.get().x;
        let left_edge = pane_left.max(origin_x + px(self.layout.ml));
        let col_left = left_edge + px(8.);
        let col_right = origin_x + px(self.layout.ml + self.layout.content) - px(8.);
        let (min_x, max_x) = if col_right >= col_left + px(tw) {
            (col_left, col_right - px(tw))
        } else {
            (col_left, (pane_right - px(tw)).max(col_left))
        };
        let place = crate::delu_mobile::selection::place_bar(
            f32::from(sp.y),
            f32::from(ep.y + elh),
            f32::from(hp.y),
            f32::from(hp.x),
            tw,
            TOOLBAR_H,
            5.,
            crate::delu_mobile::selection::BarView {
                left: f32::from(min_x),
                right: f32::from(max_x + px(tw)),
                top: f32::from(viewport.top()),
                bottom: f32::from(viewport.bottom()),
            },
        );
        let pos = point(px(place.x), px(place.y));

        let head_kind = self
            .core
            .kind_of(s.block)
            .cloned()
            .unwrap_or(BlockKind::Text);
        // A Markdown table cell keeps only inline text: no Turn into there.
        let can_turn = self.can_turn(s.block);
        let align = self.current_align();
        let mark_btn = |id: &'static str,
                        ic: &'static str,
                        tip: &'static str,
                        keys: &'static str,
                        md: Option<&'static str>,
                        mark: Mark,
                        get: fn(&Marks) -> bool| {
            let active = self.mark_active(get);
            Toggle::new(id)
                .debug_name(id)
                .editor_icon(ic)
                .pressed(active)
                .tip_md(tip, Some(keys), md)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.toggle_mark(mark, window, cx);
                    }),
                )
        };
        // Hover opens the dropdowns; a press keeps them open.
        let open = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = Some(m.clone());
                cx.notify();
            })
        };
        let hover = |m: Menu| {
            cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 0, *h, cx))
        };
        let content_top = crate::window_frame::content(window).top();
        let bottom = crate::window_frame::content(window).bottom();
        let turn_below = (bottom - pos.y - px(52.)).max(px(0.));
        let turn_above = (pos.y - content_top - px(8.)).max(px(0.));
        let turn_up = turn_below < px(338.) && turn_above > turn_below;
        let turn_height = if turn_up { turn_above } else { turn_below }.min(px(338.));
        let more_height = px(2. * PAD + 2. * row_h());
        let more_above = (pos.y - px(10.)).max(px(0.));
        let more_below = (bottom - pos.y - px(52.)).max(px(0.));
        // Down unless it doesn't fit there, like the other dropdowns.
        let more_up = more_below < more_height && more_above > more_below;
        let drop = |m: Menu, x: f32| {
            div()
                .id("tb-drop")
                .absolute()
                .when(matches!(m, Menu::TurnInto) && turn_up, |d| {
                    d.bottom(px(TOOLBAR_H + 4.))
                })
                .when(!matches!(m, Menu::TurnInto) || !turn_up, |d| {
                    d.top(px(TOOLBAR_H + 4.))
                })
                .left(px(x))
                .on_hover(cx.listener(move |e: &mut Editor, h: &bool, _, cx| {
                    e.tb_drop_over(m.clone(), 1, *h, cx)
                }))
        };
        // A menu's trigger: its glyph and a chevron, `muted` while the menu is open.
        let trigger = |id: &'static str, ic: &str, m: Menu| {
            Button::ghost(id)
                .debug_name(id)
                .sized(ButtonSize::Sm)
                .editor_icon(ic.to_string())
                .icon_end("chevron-down")
                .aria_label(if m == Menu::TurnInto {
                    "Turn into"
                } else {
                    "Align"
                })
                .has_popup()
                .selected(dropdown.as_ref() == Some(&m))
        };
        let align_icon = match align {
            Align::Left => "align-left",
            Align::Center => "align-center",
            Align::Right => "align-right",
        };

        // Where the dropdowns' buttons start; the colour panel is wider than the
        // bar's right-hand section, so it is right-aligned inside the bar
        // instead of hanging past its edge (#95).
        let x_turn = at_x
            .get(if all_plain { 3 } else { 5 })
            .copied()
            .unwrap_or(0.);
        let x_align = at_x.get(6).copied().unwrap_or(0.);
        // a Markdown page and plain text have no colour button: nothing to place
        let x_color = if self.markdown || all_plain {
            0.
        } else {
            f32::min(color_x(&at_x), tw - CALLOUT_PANEL_W).max(0.)
        };
        let sep = ButtonGroupSeparator::new;
        // Highlight and Note first: they are what the app is for (DESIGN.md §7).
        // The pear tile is the highlighter's, as on the phone's bar.
        let reader_btn = |id: &'static str, label: &'static str, w: f32, highlight: bool| {
            // the cap the action has now, from Settings › Shortcuts (B3, QA 49 B3)
            let keys = if highlight {
                crate::shortcuts::hint("Highlight", "⌘ + ⇧ + Y")
            } else {
                crate::shortcuts::hint("MarginNote", "⌘ + ⇧ + K")
            };
            let tile = if highlight {
                div()
                    .flex_none()
                    .size(px(24.))
                    .rounded(px(7.))
                    .bg(crate::delu_theme::color(crate::delu_theme::Token::Hl))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::design::icon(
                        "marker",
                        16.,
                        crate::delu_theme::color(crate::delu_theme::Token::HlInk),
                    ))
                    .into_any_element()
            } else {
                crate::design::icon("note-bubble", 16., crate::design::color::foreground())
                    .into_any_element()
            };
            div()
                .id(id)
                // tests/e2e clicks it too
                .debug_selector(move || id.into())
                .flex_none()
                .h(px(32.))
                .w(px(w))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(g.button_r))
                .cursor_default()
                .text_size(px(g.text))
                .text_color(crate::design::color::foreground())
                .hover(|s| s.bg(crate::design::color::muted()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        if highlight {
                            window.dispatch_action(Box::new(crate::delu_reader::Highlight), cx);
                        } else {
                            window.dispatch_action(Box::new(crate::delu_reader::MarginNote), cx);
                        }
                    }),
                )
                .tip_md(label, Some(keys), None)
                .child(tile)
                .child(label)
        };
        let copy_btn = div()
            .id("tb-copy")
            .when(cfg!(test), |d| d.debug_selector(|| "tb-copy".into()))
            .flex_none()
            .h(px(32.))
            .w(px(copy_w))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(g.button_r))
            .cursor_default()
            .text_size(px(g.text))
            .text_color(crate::design::color::foreground())
            .hover(|s| s.bg(crate::design::color::muted()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    let _ = e.copy_selection(cx);
                }),
            )
            .tip_md("Copy", Some(crate::shortcuts::hint("Copy", "⌘ + C")), None)
            .child(crate::design::icon(
                "copy",
                16.,
                crate::design::color::foreground(),
            ))
            .child("Copy");
        // Aa opens the format group; the toggle's fill is the group's open state.
        let aa_btn = div()
            .id("tb-format")
            .when(cfg!(test), |d| d.debug_selector(|| "tb-format".into()))
            .flex_none()
            .child(
                Toggle::new("tb-format-toggle")
                    .label("Aa")
                    .pressed(format_open)
                    .tip_above("Format", None)
                    // on the toggle, so that a screen reader's press on it opens the group
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, _, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            if e.tb_format_open() {
                                e.tb_format = false;
                                e.tb_format_block = None;
                            } else {
                                e.tb_format = true;
                                e.tb_format_block = Some(e.core.ordered().0.block);
                            }
                            cx.notify();
                        }),
                    ),
            );
        let mut bar = Toolbar::new("toolbar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!all_plain, |d| {
                d.child(reader_btn("tb-highlight", "Highlight", hl_w, true))
                    .child(reader_btn("tb-note", "Note", note_w, false))
            })
            .child(copy_btn)
            .child(aa_btn);
        if format_open {
            bar = bar.child(sep()).when(can_turn, |d| {
                d.child(
                    trigger("tb-turn", kind_icon(&head_kind), Menu::TurnInto)
                        .on_hover(hover(Menu::TurnInto))
                        .on_mouse_down(MouseButton::Left, open(Menu::TurnInto)),
                )
            });
            bar = bar
                .when(!self.markdown && !all_plain, |d| {
                    d.child(
                        trigger("tb-align", align_icon, Menu::Align)
                            .on_hover(hover(Menu::Align))
                            .on_mouse_down(MouseButton::Left, open(Menu::Align)),
                    )
                    .child(sep())
                })
                .when(!all_plain, |d| {
                    d.child(mark_btn(
                        "tb-b",
                        "bold",
                        crate::settings::text("粗体"),
                        crate::shortcuts::hint("editor::Bold", "⌘ + B"),
                        Some(crate::settings::text("**文本** 空格")),
                        Mark::Bold,
                        |m| m.bold,
                    ))
                    .child(mark_btn(
                        "tb-s",
                        "strikethrough",
                        crate::settings::text("删除线"),
                        crate::shortcuts::hint("editor::Strike", "⌘ + Shift + X"),
                        Some(crate::settings::text("~~文本~~ 空格")),
                        Mark::Strike,
                        |m| m.strike,
                    ))
                    .child(mark_btn(
                        "tb-i",
                        "italic",
                        crate::settings::text("斜体"),
                        crate::shortcuts::hint("editor::Italic", "⌘ + I"),
                        Some(crate::settings::text("*文本* 空格")),
                        Mark::Italic,
                        |m| m.italic,
                    ))
                    .child(mark_btn(
                        "tb-u",
                        "underline",
                        crate::settings::text("下划线"),
                        crate::shortcuts::hint("editor::Underline", "⌘ + U"),
                        Some(crate::settings::text("~文本~ 空格")),
                        Mark::Underline,
                        |m| m.underline,
                    ))
                })
                .when(!from_plain, |d| {
                    d.child(
                        // 链接到笔记 opens the note picker (wrapping the selection as its
                        // label); it makes one, so it is never pressed: a toggle for its size
                        Toggle::new("tb-link")
                            .debug_name("tb-link")
                            .editor_icon("link")
                            .tip_above(crate::settings::tr("链接到笔记", "Link to a note"), None)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.open_note_link(window, cx);
                                }),
                            ),
                    )
                    .child(
                        // 链接到网站 makes a web link from the selection, as 链接 did
                        Toggle::new("tb-web-link")
                            .debug_name("tb-web-link")
                            .editor_icon("globe")
                            .tip_above(crate::settings::tr("链接到网站", "Link to a website"), None)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.link_from_selection(window, cx);
                                }),
                            ),
                    )
                })
                .when(!all_plain, |d| {
                    d.child(mark_btn(
                        "tb-code",
                        "code",
                        crate::settings::text("代码"),
                        crate::shortcuts::hint("editor::InlineCode", "⌘ + Control + C"),
                        Some(crate::settings::text("`代码`")),
                        Mark::Code,
                        |m| m.code,
                    ))
                })
                .when(!from_plain, |d| {
                    d.child(
                        // 转为公式 acts, it is never pressed; a toggle for its size, as 链接
                        Toggle::new("tb-equation")
                            .debug_name("tb-equation")
                            .editor_icon("sigma")
                            .tip_md(
                                crate::settings::text("转为公式"),
                                None,
                                Some(crate::settings::text("$$文字$$")),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.menu = None;
                                    e.selection_to_equation(window, cx);
                                }),
                            ),
                    )
                })
                .when(!self.markdown && !all_plain, |d| {
                    d.child(self.color_split("tb-color", matches!(dropdown, Some(Menu::Color)), cx))
                })
                .child(sep())
                .child(
                    Button::ghost("tb-more")
                        .debug_name("tb-more")
                        .sized(ButtonSize::Sm)
                        .editor_icon("layout-grid")
                        .has_popup()
                        .selected(matches!(dropdown, Some(Menu::TbMore)))
                        .on_hover(hover(Menu::TbMore))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, _, cx| {
                                cx.stop_propagation();
                                e.menu = Some(Menu::TbMore);
                                cx.notify();
                            }),
                        ),
                );
        }

        let drop_el: Option<AnyElement> = match dropdown {
            Some(Menu::TurnInto) => {
                let mut list = self
                    .owned(Popover::new("tb-turn-menu"), cx)
                    .menu()
                    .w(px(crate::design::menu_w::SM))
                    .fit(f32::from(turn_height))
                    .on_scroll(|_, _, cx| cx.stop_propagation());
                for (i, it) in TURN_ITEMS.iter().enumerate() {
                    let k = (it.kind)();
                    if self.markdown && matches!(k, BlockKind::Callout { .. }) {
                        continue;
                    }
                    let active = menus::same_kind(&head_kind, &k);
                    list = list.child(
                        row(("tt", i), it.icon, it.label, false, false)
                            .checked(active)
                            .on_click(cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                e.menu = None;
                                e.turn(k.clone(), false, window, cx);
                            })),
                    );
                }
                Some(drop(Menu::TurnInto, x_turn).child(list).into_any_element())
            }
            Some(Menu::Align) => {
                let item = |id: &'static str,
                            ic: &'static str,
                            label: &'static str,
                            keys: &'static str,
                            a: Align| {
                    row(id, ic, label, false, false)
                        .checked(align == a)
                        .tip_above(label, Some(keys))
                        .on_click(cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.align(a, window, cx);
                        }))
                };
                let list = self
                    .owned(Popover::new("tb-align-menu"), cx)
                    .menu()
                    .w(px(crate::design::menu_w::SM))
                    .child(item(
                        "ta-l",
                        "align-left",
                        crate::settings::text("左对齐"),
                        crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L"),
                        Align::Left,
                    ))
                    .child(item(
                        "ta-c",
                        "align-center",
                        crate::settings::text("居中对齐"),
                        crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E"),
                        Align::Center,
                    ))
                    .child(item(
                        "ta-r",
                        "align-right",
                        crate::settings::text("右对齐"),
                        crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R"),
                        Align::Right,
                    ));
                Some(drop(Menu::Align, x_align).child(list).into_any_element())
            }
            Some(Menu::Color) => Some(
                drop(Menu::Color, x_color)
                    .child(self.owned(self.color_panel(None, cx), cx))
                    .into_any_element(),
            ),
            Some(Menu::TbMore) => Some(
                div()
                    .absolute()
                    .when(more_up, |d| d.bottom(px(TOOLBAR_H + 4.)))
                    .when(!more_up, |d| d.top(px(TOOLBAR_H + 4.)))
                    .right_0()
                    .child(self.owned(self.tb_more_menu(cx), cx))
                    .into_any_element(),
            ),
            _ => None,
        };
        Some(at(self.rel(pos), Anchor::TopLeft, bar.overlays(drop_el)))
    }
}

/// The table toolbar's items: merge, |, palette, |, T▾, |, ≡▾, |, five marks,
/// A▾; + |, delete for whole rows / columns. Markdown drops the palette and A▾.
fn table_toolbar_widths(md: bool, whole: bool) -> Vec<f32> {
    use crate::design::toolbar::w;
    let mut v = vec![w::BUTTON, w::SEPARATOR];
    if !md {
        v.extend([w::BUTTON, w::SEPARATOR, w::DROPDOWN, w::SEPARATOR])
    }
    v.extend([w::DROPDOWN, w::SEPARATOR]);
    v.extend([w::TOGGLE; 5]);
    if !md {
        v.push(w::SPLIT)
    }
    if whole {
        v.extend([w::SEPARATOR, w::BUTTON])
    }
    v
}

impl Editor {
    /// The toolbars' A▾: a split button (`ButtonGroup` of two ghost
    /// `icon-sm` buttons). The A applies the last used colors at once (by
    /// default the yellow highlight); the chevron opens the panel on hover.
    /// The A's colours are content and stay.
    fn color_split(&self, id: &'static str, open: bool, cx: &Context<Self>) -> ButtonGroup {
        let (lt, lb) = self.last_color.clone();
        ButtonGroup::new()
            .child(
                Button::ghost((id, 0usize))
                    .sized(ButtonSize::Sm)
                    .child(
                        div()
                            .size(px(20.))
                            .rounded(px(2.))
                            .when_some(lb.as_ref().and_then(|c| theme::bg_color(&c.0)), |d, c| {
                                d.bg(c)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(16.))
                            .text_color({
                                let c = lt
                                    .as_ref()
                                    .and_then(|c| theme::text_color(&c.0))
                                    .unwrap_or(Theme::text());
                                if lb.is_some() {
                                    crate::theme::on_mark(c)
                                } else {
                                    c
                                }
                            })
                            .child("A"),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            let (t, b) = e.last_color.clone();
                            e.apply_color(Some(t), Some(b), window, cx);
                        }),
                    ),
            )
            .child(
                Button::ghost((id, 1usize))
                    .sized(ButtonSize::Sm)
                    .icon("chevron-down")
                    .has_popup()
                    .selected(open)
                    .on_hover(
                        cx.listener(|e, h: &bool, _, cx| e.tb_drop_over(Menu::Color, 0, *h, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.menu = Some(Menu::Color);
                            cx.notify();
                        }),
                    ),
            )
    }

    /// Window bounds of the selected cells and of the table's top edge.
    fn cell_sel_rect(&self) -> Option<(Bounds<Pixels>, Pixels)> {
        let (id, r) = self.core.cell_range()?;
        let l = self.probed(Probe::Bar(id, true, r.left))?;
        let rr = self.probed(Probe::Bar(id, true, r.right))?;
        let t = self.probed(Probe::Bar(id, false, r.top))?;
        let b = self.probed(Probe::Bar(id, false, r.bottom))?;
        let table_top = self.probed(Probe::Bar(id, true, 0))?.bottom();
        Some((
            Bounds::from_corners(point(l.left(), t.top()), point(rr.right(), b.bottom())),
            table_top,
        ))
    }

    /// The toolbar over selected table cells: no text toolbar and no
    /// context menu, so this bar carries the cell operations.
    fn table_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.core.cell_sel?;
        // A Markdown file keeps only inline text in a cell: no colours or vertical alignment,
        // as the text toolbar leaves them out. Turn into asks the block itself (`can_turn`).
        let md = self.markdown;
        let can_turn = self
            .core
            .cell_text_blocks()
            .first()
            .is_some_and(|b| self.can_turn(*b));
        let dropdown = match &self.menu {
            None => None,
            Some(Menu::TurnInto) if !can_turn => None,
            Some(m @ (Menu::TurnInto | Menu::Align | Menu::Color | Menu::CellBg)) => {
                Some(m.clone())
            }
            _ => return None,
        };
        if self.toolbar_hidden
            || self.selecting.is_some()
            || self.tables.drag.is_some()
            || !self.has_keys(window, cx)
        {
            return None;
        }
        let (range_top, whole) = {
            let (_, r) = self.core.cell_range()?;
            (r.top, s.kind != CellSelKind::Range)
        };
        let (rect, table_top) = self.cell_sel_rect()?;
        let (at_x, w) = toolbar_layout(&table_toolbar_widths(md, whole));
        let viewport = self.page.viewport_bounds();
        let pane_left = viewport.left() + px(12.);
        let pane_right = viewport.right() - px(12.);
        // Same two-sided clamp as the text toolbar (#95).
        let x = (rect.center().x - px(w / 2.))
            .max(pane_left)
            .min((pane_right - px(w)).max(pane_left));
        let bottom = if range_top == 0 {
            table_top - px(22.)
        } else {
            rect.top() - px(15.)
        };
        let y = if bottom - px(TOOLBAR_H) >= viewport.top() {
            bottom - px(TOOLBAR_H)
        } else {
            rect.bottom() + px(15.)
        };

        let cell = self.core.first_selected_cell();
        let valign = cell.and_then(|c| c.valign.clone());
        let cur_bg = cell.and_then(|c| c.bg.clone());
        let n_cells = self.core.selected_cells().len();
        let merged = self.core.merged_selected().is_some();
        let head_kind = self
            .core
            .cell_text_blocks()
            .first()
            .and_then(|id| self.core.kind_of(*id).cloned())
            .unwrap_or(BlockKind::Text);
        let align = self.current_align();

        let sep = ButtonGroupSeparator::new;
        let toggle = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = if e.menu.as_ref() == Some(&m) {
                    None
                } else {
                    Some(m.clone())
                };
                cx.notify();
            })
        };
        // Hover opens the dropdowns; a press keeps them open.
        let open = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = Some(m.clone());
                cx.notify();
            })
        };
        let hover = |m: Menu| {
            cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 0, *h, cx))
        };
        let turn_below = (crate::window_frame::content(window).bottom() - y - px(52.)).max(px(0.));
        let turn_above = (y - crate::window_frame::content(window).top() - px(8.)).max(px(0.));
        let turn_up = turn_below < px(338.) && turn_above > turn_below;
        let turn_height = if turn_up { turn_above } else { turn_below }.min(px(338.));
        let drop = |m: Menu, x: f32| {
            div()
                .id("ttb-drop")
                .absolute()
                .when(matches!(m, Menu::TurnInto) && turn_up, |d| {
                    d.bottom(px(TOOLBAR_H + 4.))
                })
                .when(!matches!(m, Menu::TurnInto) || !turn_up, |d| {
                    d.top(px(TOOLBAR_H + 4.))
                })
                .left(px(x))
                .on_hover(cx.listener(move |e: &mut Editor, h: &bool, _, cx| {
                    e.tb_drop_over(m.clone(), 1, *h, cx)
                }))
        };
        // A menu's trigger: its glyph and a chevron, `muted` while the menu is open.
        let trigger = |id: &'static str, ic: &str, m: Menu| {
            Button::ghost(id)
                .debug_name(id)
                .sized(ButtonSize::Sm)
                .editor_icon(ic.to_string())
                .icon_end("chevron-down")
                .aria_label(if m == Menu::TurnInto {
                    "Turn into"
                } else {
                    "Align"
                })
                .has_popup()
                .selected(dropdown.as_ref() == Some(&m))
        };
        let mark_btn = |id: &'static str,
                        ic: &'static str,
                        tip: &'static str,
                        keys: &'static str,
                        md: Option<&'static str>,
                        mark: Mark,
                        get: fn(&Marks) -> bool| {
            let active = self.mark_active(get);
            Toggle::new(id)
                .editor_icon(ic)
                .pressed(active)
                .tip_md(tip, Some(keys), md)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.toggle_mark(mark, window, cx);
                    }),
                )
        };

        let merge_btn = if merged {
            Button::ghost("ttb-merge")
                .sized(ButtonSize::Sm)
                .editor_icon("split-cells")
                .tip_above(crate::settings::text("拆分单元格"), None)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.core.table_unmerge();
                        e.changed(window, cx);
                    }),
                )
        } else if n_cells >= 2 {
            Button::ghost("ttb-merge")
                .sized(ButtonSize::Sm)
                .editor_icon("merge-cells")
                .tip_above(crate::settings::text("合并单元格"), None)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.core.table_merge();
                        e.changed(window, cx);
                    }),
                )
        } else {
            Button::ghost("ttb-merge")
                .sized(ButtonSize::Sm)
                .editor_icon("merge-cells")
                .disabled(true)
        };
        let align_icon = match align {
            Align::Left => "align-left",
            Align::Center => "align-center",
            Align::Right => "align-right",
        };
        let mut bar = Toolbar::new("table-toolbar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(merge_btn)
            .when(!md, |d| {
                d.child(sep()).child(
                    Button::ghost("ttb-bg")
                        .sized(ButtonSize::Sm)
                        .editor_icon("palette")
                        .has_popup()
                        .selected(matches!(dropdown, Some(Menu::CellBg)))
                        .when(!matches!(dropdown, Some(Menu::CellBg)), |d| {
                            d.tip_above(crate::settings::text("单元格背景颜色"), None)
                        })
                        .on_mouse_down(MouseButton::Left, toggle(Menu::CellBg)),
                )
            })
            .when(can_turn, |d| {
                d.child(sep()).child(
                    trigger("ttb-turn", kind_icon(&head_kind), Menu::TurnInto)
                        .on_hover(hover(Menu::TurnInto))
                        .on_mouse_down(MouseButton::Left, open(Menu::TurnInto)),
                )
            })
            .child(sep())
            .child(
                trigger("ttb-align", align_icon, Menu::Align)
                    .on_hover(hover(Menu::Align))
                    .on_mouse_down(MouseButton::Left, open(Menu::Align)),
            )
            .child(sep())
            .child(mark_btn(
                "ttb-b",
                "bold",
                crate::settings::text("粗体"),
                crate::shortcuts::hint("editor::Bold", "⌘ + B"),
                Some(crate::settings::text("**文本** 空格")),
                Mark::Bold,
                |m| m.bold,
            ))
            .child(mark_btn(
                "ttb-s",
                "strikethrough",
                crate::settings::text("删除线"),
                crate::shortcuts::hint("editor::Strike", "⌘ + Shift + X"),
                Some(crate::settings::text("~~文本~~ 空格")),
                Mark::Strike,
                |m| m.strike,
            ))
            .child(mark_btn(
                "ttb-i",
                "italic",
                crate::settings::text("斜体"),
                crate::shortcuts::hint("editor::Italic", "⌘ + I"),
                Some(crate::settings::text("*文本* 空格")),
                Mark::Italic,
                |m| m.italic,
            ))
            .child(mark_btn(
                "ttb-u",
                "underline",
                crate::settings::text("下划线"),
                crate::shortcuts::hint("editor::Underline", "⌘ + U"),
                Some(crate::settings::text("~文本~ 空格")),
                Mark::Underline,
                |m| m.underline,
            ))
            .child(mark_btn(
                "ttb-code",
                "code",
                crate::settings::text("代码"),
                crate::shortcuts::hint("editor::InlineCode", "⌘ + Control + C"),
                Some(crate::settings::text("`代码`")),
                Mark::Code,
                |m| m.code,
            ))
            .when(!md, |d| {
                d.child(self.color_split("ttb-color", matches!(dropdown, Some(Menu::Color)), cx))
            });
        if whole {
            let label = if s.kind == CellSelKind::Cols {
                crate::settings::text("删除列")
            } else {
                crate::settings::text("删除行")
            };
            bar = bar.child(sep()).child(
                Button::ghost("ttb-del")
                    .sized(ButtonSize::Sm)
                    .tip_above(label, None)
                    .child(icon(
                        "bin",
                        16.,
                        if self.tables.danger {
                            color::destructive()
                        } else {
                            color::foreground()
                        },
                    ))
                    .on_hover(cx.listener(|e, hovered: &bool, _, cx| {
                        if e.tables.danger != *hovered {
                            e.tables.danger = *hovered;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.tables.danger = false;
                            e.core.table_delete_selected();
                            e.changed(window, cx);
                        }),
                    ),
            );
        }

        // merge, |, (palette, |,) T▾, |, ≡▾, |, five marks, (A▾)
        let x_bg = if md { 0. } else { at_x[2] };
        let x_turn = if md { 0. } else { at_x[4] };
        let x_align = if md { at_x[2] } else { at_x[6] };
        let x_color = if md {
            0.
        } else {
            f32::min(at_x[13], w - CALLOUT_PANEL_W).max(0.)
        };
        let drop_el: Option<AnyElement> = match dropdown {
            Some(Menu::TurnInto) => {
                let mut list = self
                    .owned(Popover::new("ttb-turn-menu"), cx)
                    .menu()
                    .w(px(crate::design::menu_w::SM))
                    .fit(f32::from(turn_height))
                    .on_scroll(|_, _, cx| cx.stop_propagation());
                for (i, it) in TURN_ITEMS.iter().enumerate() {
                    let k = (it.kind)();
                    if matches!(k, BlockKind::Callout { .. }) {
                        continue;
                    }
                    let active = menus::same_kind(&head_kind, &k);
                    list = list.child(
                        row(("ttt", i), it.icon, it.label, false, false)
                            .checked(active)
                            .on_click(cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                e.menu = None;
                                e.turn(k.clone(), false, window, cx);
                            })),
                    );
                }
                Some(drop(Menu::TurnInto, x_turn).child(list).into_any_element())
            }
            Some(Menu::Align) => {
                let item = |id: &'static str,
                            ic: &'static str,
                            label: &'static str,
                            active: bool,
                            keys: Option<&'static str>| {
                    let r = row(id, ic, label, false, false).checked(active);
                    match keys {
                        Some(k) => r.tip_right(label, Some(k)),
                        None => r,
                    }
                };
                let h = |id, ic, label, keys, a: Align| {
                    item(id, ic, label, align == a, Some(keys)).on_click(cx.listener(
                        move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.align(a, window, cx);
                        },
                    ))
                };
                let v = |id, ic, label, value: Option<&'static str>| {
                    item(id, ic, label, valign.as_deref() == value, None).on_click(cx.listener(
                        move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.core.table_set_valign(value);
                            e.changed_preserving_viewport(window, cx);
                        },
                    ))
                };
                let list = self
                    .owned(Popover::new("ttb-align-menu"), cx)
                    .menu()
                    .w(px(crate::design::menu_w::SM))
                    .child(h(
                        "tta-l",
                        "align-left",
                        crate::settings::text("左对齐"),
                        crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L"),
                        Align::Left,
                    ))
                    .child(h(
                        "tta-c",
                        "align-center",
                        crate::settings::text("居中对齐"),
                        crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E"),
                        Align::Center,
                    ))
                    .child(h(
                        "tta-r",
                        "align-right",
                        crate::settings::text("右对齐"),
                        crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R"),
                        Align::Right,
                    ))
                    .when(!md, |d| {
                        d.child(separator_h())
                            .child(v(
                                "tta-t",
                                "valign-top",
                                crate::settings::text("顶部对齐"),
                                None,
                            ))
                            .child(v(
                                "tta-m",
                                "valign-middle",
                                crate::settings::text("垂直居中"),
                                Some("middle"),
                            ))
                            .child(v(
                                "tta-b",
                                "valign-bottom",
                                crate::settings::text("底部对齐"),
                                Some("bottom"),
                            ))
                    });
                Some(drop(Menu::Align, x_align).child(list).into_any_element())
            }
            Some(Menu::Color) => Some(
                drop(Menu::Color, x_color)
                    .child(self.owned(self.color_panel(None, cx), cx))
                    .into_any_element(),
            ),
            Some(Menu::CellBg) => Some(
                div()
                    .absolute()
                    .top(px(TOOLBAR_H + 4.))
                    .left(px(x_bg))
                    .child(self.owned(self.cell_bg_panel(cur_bg, cx), cx))
                    .into_any_element(),
            ),
            _ => None,
        };
        Some(at(
            self.rel(point(x, y)),
            Anchor::TopLeft,
            bar.overlays(drop_el),
        ))
    }

    /// 单元格背景颜色 (230 × 142): 2 × 8 swatches and 恢复默认.
    fn cell_bg_panel(&self, cur: Option<ColorName>, cx: &mut Context<Self>) -> Popover {
        let set = |v: Option<ColorName>| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.menu = None;
                e.core.table_set_bg(v.clone());
                e.changed_preserving_viewport(window, cx);
            })
        };
        let mut grid = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        for (i, name) in theme::CELL_BG_COLORS.iter().enumerate() {
            let sel = cur.as_ref().map(|c| c.0.as_str()) == *name;
            let inner = match name.and_then(theme::bg_swatch) {
                Some(fill) => div().bg(fill),
                None => none_swatch(),
            };
            grid = grid.child(
                swatch(
                    ("cbg", i),
                    colour_name(*name, "cell background"),
                    sel,
                    name.is_none(),
                    inner,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    set(name.map(|n| ColorName(n.to_string()))),
                ),
            );
        }
        Popover::new("cell-bg-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(color_title(crate::settings::text("单元格背景颜色")))
            .child(grid)
            .child(
                Button::outline("cell-bg-reset")
                    .sized(ButtonSize::Xs)
                    .mt(px(12.))
                    .w_full()
                    .label(crate::settings::text("恢复默认"))
                    .on_mouse_down(MouseButton::Left, set(None)),
            )
    }

    /// The handle menu of a table: 缩进›, 剪切 / 复制 / 删除, the 标题行 /
    /// 标题列 switches, 均分列宽 and 在下方添加.
    fn table_block_menu(
        &self,
        block: BlockId,
        (hrow, hcol): (bool, bool),
        sub: Option<BlockSub>,
        r: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let act = |a: BlockAct| {
            cx.listener(move |e: &mut Editor, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                e.block_menu_action(block, a.clone(), window, cx);
            })
        };
        let set_sub = |s: Option<BlockSub>| {
            crate::design::sub_move(cx.listener(
                move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                    if let Some(Menu::Block { sub, .. }) = &mut e.menu
                        && *sub != s
                    {
                        *sub = s;
                        cx.notify();
                    }
                },
            ))
        };
        let plain = |id: &'static str, ic: &'static str, label: &'static str, a: BlockAct| {
            row(id, ic, label, false, false)
                .on_mouse_move(set_sub(None))
                .on_click(act(a))
        };
        let toggle =
            |id: &'static str, ic: &'static str, label: &'static str, on: bool, a: BlockAct| {
                plain(id, ic, label, a).switch(on)
            };
        let m = self
            .owned(Popover::new("block-menu"), cx)
            .menu()
            .w(px(MENU_W))
            .child(
                row(
                    "bm-indent",
                    "indent-align",
                    crate::settings::text("缩进"),
                    true,
                    sub == Some(BlockSub::Indent),
                )
                .on_mouse_move(set_sub(Some(BlockSub::Indent)))
                .opens(opens_sub(BlockSub::Indent, cx)),
            )
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(plain(
                "bm-cut",
                "scissors",
                crate::settings::text("剪切"),
                BlockAct::Cut,
            ))
            .child(plain(
                "bm-copy",
                "copy",
                crate::settings::text("复制"),
                BlockAct::Copy,
            ))
            .child(plain(
                "bm-del",
                "trash-2",
                crate::settings::text("删除"),
                BlockAct::Delete,
            ))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(toggle(
                "bm-hrow",
                "header-row",
                crate::settings::text("标题行"),
                hrow,
                BlockAct::HeaderRow,
            ))
            .child(toggle(
                "bm-hcol",
                "header-col",
                crate::settings::text("标题列"),
                hcol,
                BlockAct::HeaderCol,
            ))
            .child(plain(
                "bm-dist",
                "distribute-cols",
                crate::settings::text("均分列宽"),
                BlockAct::DistributeCols,
            ))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(add_below_row(matches!(sub, Some(BlockSub::Add(_))), cx));
        let sub_el = (sub == Some(BlockSub::Indent)).then(|| {
            let indent_row = |id: &'static str,
                              ic: &'static str,
                              label: &'static str,
                              keys: Option<&'static str>,
                              enabled: bool,
                              a: BlockAct| {
                if enabled {
                    let r = row(id, ic, label, false, false).on_click(act(a));
                    match keys {
                        Some(k) => r.tip_right(label, Some(k)),
                        None => r,
                    }
                } else {
                    row_off(id, ic, label)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                }
            };
            crate::design::beside_in(
                MENU_W,
                0.,
                4.,
                self.owned_sub(Popover::new("bm-indent-sub"), cx)
                    .menu()
                    .submenu()
                    .w(px(MENU_W))
                    .child(indent_row(
                        "in-inc",
                        "indent-increase",
                        crate::settings::text("增加缩进"),
                        None,
                        self.core.can_indent(block),
                        BlockAct::Indent,
                    ))
                    .child(indent_row(
                        "in-dec",
                        "indent-decrease",
                        crate::settings::text("减少缩进"),
                        Some("Shift + Tab"),
                        self.core.can_outdent(block),
                        BlockAct::Outdent,
                    )),
            )
        });
        let el = div()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m)
            .children(sub_el);
        Some(at(
            self.rel(point(r.left(), r.bottom() + px(4.))),
            Anchor::TopLeft,
            el,
        ))
    }
}

/// What "Use this one" says of the version it keeps, the menu's line and the sheet's: the other
/// device's, by its name where one is known.
fn other_stays(device: &str) -> (String, String) {
    let (short, whose) = if device == "another device" {
        (
            "the other version stays".to_owned(),
            "The other version".to_owned(),
        )
    } else {
        (format!("{device}'s stays"), format!("{device}'s version"))
    };
    (short, format!("{whose} stays; yours goes to History"))
}

/// The first line of words in a version, as the note would read it.
fn first_words(version: &str) -> String {
    let mut words = String::new();
    delu_doc::markdown::parse_file(version, "", None).for_each_block(|b| {
        if words.is_empty() {
            words = b
                .text
                .text
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned();
        }
    });
    words
}

#[cfg(test)]
mod tests {
    use super::{color_x, other_stays, toolbar_widths};

    #[test]
    fn use_this_one_says_whose_version_stays() {
        assert_eq!(
            other_stays("Pixel"),
            (
                "Pixel's stays".to_owned(),
                "Pixel's version stays; yours goes to History".to_owned()
            )
        );
        assert_eq!(
            other_stays("another device"),
            (
                "the other version stays".to_owned(),
                "The other version stays; yours goes to History".to_owned()
            )
        );
    }

    /// The bar's slots: Highlight, Note, Copy and Aa form the primary row, and the
    /// format group behind Aa keeps the colour split third from the end (Markdown open
    /// draws no colour split; closed draws no format group at all).
    #[test]
    fn the_bar_has_a_colour_slot_after_the_format_group() {
        use crate::design::toolbar::w;
        let closed = toolbar_widths(false, false, false, false, 100., 60., 70., 40.);
        assert_eq!(closed, vec![100., 60., 70., 40.]);
        let md = toolbar_widths(true, true, false, false, 100., 60., 70., 40.);
        let rich = toolbar_widths(false, true, false, false, 100., 60., 70., 40.);
        assert_eq!(md.len(), 16);
        assert_eq!(rich.len(), 19);
        assert_eq!((rich[0], rich[1], rich[2], rich[3]), (100., 60., 70., 40.));
        assert_eq!(rich[5], w::DROPDOWN);
        assert_eq!(rich[6], w::DROPDOWN);
        let (at, _) = crate::design::toolbar::toolbar_layout(&rich);
        assert_eq!(color_x(&at), at[16]);
        assert_eq!(rich[16], w::SPLIT);
        assert!(!md.contains(&w::SPLIT));
    }

    /// In a code block the bar keeps Copy, Aa, Turn into and the grid: nothing that cannot
    /// work there has a slot.
    #[test]
    fn the_bar_has_no_slot_for_what_plain_text_cannot_take() {
        use crate::design::toolbar::w;
        let closed = toolbar_widths(false, false, true, true, 100., 60., 70., 40.);
        assert_eq!(closed, vec![70., 40.]);
        let open = toolbar_widths(false, true, true, true, 100., 60., 70., 40.);
        let turn = [w::SEPARATOR, w::DROPDOWN, w::SEPARATOR, w::BUTTON];
        assert_eq!(open, [&[70., 40.][..], &turn[..]].concat());
        // from a code block into the text: formatting and colour stay, no link starts
        let from = toolbar_widths(false, true, true, false, 100., 60., 70., 40.);
        assert_eq!(from.len(), 16);
        assert!(from.contains(&w::SPLIT));
    }
}
