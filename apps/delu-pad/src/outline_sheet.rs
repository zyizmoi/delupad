//! The phone's outline sheet (spec §5.3): the catalogue entries as a bottom sheet over the
//! note, opened from the top-bar ⋯ menu's Outline row. Desktop and tablet keep the in-page
//! catalogue; on Compact the editor draws none of it.

use crate::app::{View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::design::motion;
use crate::editor::catalogue::CatEntry;
use crate::editor::core::TITLE;
use crate::model::BlockId;
use crate::window_frame::RoundWindow as _;
use gpui::{
    Anchor, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder, px,
};

/// Sheet row height: the phone row rule (design-notes §11.5).
const ROW_H: f32 = 48.;
/// Indent per heading level, as the desktop catalogue.
const INDENT: f32 = 14.;
/// At most this fraction of the viewport (DESIGN §7, the sheet rule).
const MAX_FRACTION: f32 = 0.6;

fn ink(t: Token) -> gpui::Hsla {
    delu::color(t)
}

impl Workspace {
    /// Open the outline sheet (the ⋯ menu's Outline row). It never pins anything and never
    /// touches the stored catalogue preference.
    pub(crate) fn open_outline_sheet(&mut self, cx: &mut Context<Self>) {
        self.outline_sheet = true;
        cx.notify();
    }

    /// Shut it without jumping (Back/Esc/scrim). Focus returns to the note.
    pub(crate) fn close_outline_sheet(&mut self, cx: &mut Context<Self>) {
        if self.outline_sheet {
            self.outline_sheet = false;
            self.outline_refocus = true;
            cx.notify();
        }
    }

    /// Tap a heading: close, then the desktop catalogue's own jump (the caret does not move).
    pub(crate) fn outline_jump(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.outline_sheet = false;
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| e.jump_to_heading_pub(id, cx));
        }
        cx.notify();
    }

    /// Whether the ⋯ menu's Outline row may show (spec §5.2): Compact, a note open, the
    /// outline pref on, not focus mode, and the note has headings.
    pub(crate) fn outline_row_shown(&self, cx: &gpui::App) -> bool {
        if self.view != View::Doc
            || !crate::delu_mobile::metrics::current().phone()
            || crate::settings::prefs().hide_outline
            || self.focus_mode.on()
        {
            return false;
        }
        self.editor
            .as_ref()
            .is_some_and(|ed| ed.read(cx).has_outline())
    }

    /// The sheet, drawn over the note while it is open (and for its exit).
    pub(crate) fn render_outline_sheet(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let on_note = self.view == View::Doc;
        let pres = motion::presence("outline-sheet", 0, self.outline_sheet && on_note, window);
        if !pres.shown() {
            return None;
        }
        let compact = crate::delu_mobile::metrics::current().phone();
        if !compact {
            return None;
        }
        let ed = self.editor.clone()?;
        let (entries, active) = ed.read(cx).outline_snapshot();
        if entries.is_empty() {
            return None;
        }
        let leaving = pres.leaving();
        let vh = f32::from(crate::window_frame::content(window).size.height);
        let vw = f32::from(crate::window_frame::content(window).size.width);
        let header_h = 24. + 15.5 * 1.3 + 8.;
        let content_h = header_h + entries.len() as f32 * ROW_H;
        let max_h = vh * MAX_FRACTION;
        let sheet_h = content_h.min(max_h);
        let ws = cx.entity().downgrade();

        let mut rows = div().flex().flex_col();
        for (ix, e) in entries.iter().enumerate() {
            rows = rows.child(outline_row(ix, e, active, ws.clone()));
        }
        let list = div()
            .id("outline-list")
            .debug_selector(|| "outline-list".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.outline_scroll)
            .child(rows);

        let inner = div()
            .id("outline-sheet")
            .debug_selector(|| "outline-sheet".into())
            // It leaves the keys in the note: a screen reader is kept to the sheet by this.
            .a11y_modal()
            .relative()
            .w(px(vw))
            .h(px(sheet_h))
            .flex()
            .flex_col()
            .bg(ink(Token::Raised))
            .border_t_1()
            .border_color(ink(Token::Rule2))
            .rounded_t(px(crate::delu_mobile::sheet::RADIUS))
            .round_window_bottom()
            .shadow(crate::design::shadow::popover())
            .overflow_hidden()
            .px(px(18.))
            .pt(px(8.))
            .pb(px(crate::delu_mobile::insets::foot(6.)))
            .occlude()
            .child(
                div()
                    .w(px(36.))
                    .h(px(5.))
                    .rounded(px(3.))
                    .bg(ink(Token::Rule2))
                    .mx_auto()
                    .mb(px(10.)),
            )
            .child(
                div()
                    .id("outline-title")
                    .flex_none()
                    .text_size(px(15.5))
                    .line_height(px(15.5 * 1.3))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(ink(Token::Ink))
                    .mb(px(8.))
                    .child(crate::settings::tr("文档大纲", "Outline")),
            )
            .child(list);

        let sheet = motion::arrive("outline-sheet-arrive", inner)
            .travel(motion::Travel::OwnHeight)
            .spring(0.62)
            .over(motion::SHEET)
            .leave_if(leaving);

        let scrim = div()
            .id("outline-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::Hsla {
                a: 0.28 * leaving.map_or(1., |p| 1. - p),
                ..ink(Token::Ink)
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|w, _, _, cx| w.close_outline_sheet(cx)),
            )
            .on_click(cx.listener(|w, _, _, cx| w.close_outline_sheet(cx)));

        Some(
            div()
                .absolute()
                .inset_0()
                .child(scrim)
                .child(
                    gpui::deferred(
                        gpui::anchored()
                            .position(crate::window_frame::at(
                                window,
                                0.,
                                f32::from(crate::window_frame::content(window).size.height),
                            ))
                            .anchor(Anchor::BottomLeft)
                            .child(sheet),
                    )
                    .with_priority(6),
                )
                .into_any_element(),
        )
    }
}

fn outline_row(
    ix: usize,
    e: &CatEntry,
    active: Option<BlockId>,
    ws: gpui::WeakEntity<Workspace>,
) -> gpui::Stateful<gpui::Div> {
    let on = Some(e.id) == active;
    let title = e.id == TITLE;
    let name: &'static str = match ix {
        0 => "outline-row-0",
        1 => "outline-row-1",
        2 => "outline-row-2",
        3 => "outline-row-3",
        4 => "outline-row-4",
        5 => "outline-row-5",
        6 => "outline-row-6",
        7 => "outline-row-7",
        8 => "outline-row-8",
        9 => "outline-row-9",
        _ => "outline-row-n",
    };
    let id = e.id;
    let indent = INDENT * (e.level - 1) as f32;
    div()
        .id(("outline-row", ix))
        .debug_selector(move || name.into())
        .group(gpui::SharedString::from(format!("outline-row-{ix}")))
        .w_full()
        .h(px(ROW_H))
        .flex_none()
        .flex()
        .items_center()
        .pl(px(indent))
        .cursor_pointer()
        .when(on, |d| {
            d.bg(gpui::Hsla {
                a: 0.08,
                ..ink(Token::Ink)
            })
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(15.5))
                .line_height(px(15.5 * 1.3))
                .when(title || e.h1 || on, |d| {
                    d.font_weight(gpui::FontWeight::BOLD)
                })
                .text_color(if on {
                    ink(Token::Ink)
                } else {
                    ink(Token::Ink2)
                })
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(crate::ui::ui_text(e.text.clone())),
        )
        .on_click(move |_, _, cx| {
            let _ = ws.update(cx, |w, cx| w.outline_jump(id, cx));
        })
}
