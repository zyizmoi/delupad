//! 文档图标: the header's hover row (添加图标 / 展示文档信息) and the icon
//! before the title.

use super::emoji;
use super::emoji_picker::EmojiTarget;
use super::view::{Editor, EditorEvent, Menu};
use crate::design::{Button, color};
use crate::editor_theme::{self as theme, Theme};
use crate::editor_ui::{TipExt, icon};
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// What the header's icon needs between frames.
pub struct IconUi {
    /// Window bounds of the 文档图标 (last frame).
    pub icon_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    task: Option<Task<()>>,
}

impl IconUi {
    pub fn new() -> Self {
        IconUi {
            icon_bounds: Rc::default(),
            task: None,
        }
    }
}

/// The header's icon entry: a calm ghost button, shown on header hover.
fn meta_entry(id: &'static str, ic: &'static str, label: &'static str) -> Button {
    Button::ghost(id)
        .mr(px(4.))
        .text_color(color::muted_foreground())
        .opacity(0.)
        .group_hover("doc-header", |s| s.opacity(1.))
        .child(icon(ic, 16., color::muted_foreground()))
        .label(label)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl Editor {
    /// The icon is file-level meta: saved, but outside undo.
    fn set_doc_icon(&mut self, icon: Option<String>, cx: &mut Context<Self>) {
        if self.core.doc.icon == icon {
            return;
        }
        self.core.doc.icon = icon;
        self.core.generation += 1;
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    pub(super) fn pick_doc_icon(
        &mut self,
        e: Option<&'static emoji::Emoji>,
        cx: &mut Context<Self>,
    ) {
        self.set_doc_icon(e.map(|e| e.char.to_string()), cx);
    }

    /// 添加图标: a random emoji at once, then its picker opens on it.
    fn add_doc_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_doc_icon(Some(emoji::random_pick().char.to_string()), cx);
        self.icon_ui.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = this.update_in(cx, |e, window, cx| {
                if !matches!(
                    e.menu,
                    Some(Menu::Emoji {
                        target: EmojiTarget::DocIcon,
                        ..
                    })
                ) {
                    e.toggle_emoji_picker(EmojiTarget::DocIcon, window, cx);
                }
            });
        }));
    }

    /// The 添加图标 row: shown on header hover.
    pub(super) fn header_entries(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let doc = &self.core.doc;
        let nothing_to_add = self.markdown || doc.icon.is_some();
        if self.read_only || (nothing_to_add && !self.info.hidden) {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(px(20.))
                // optically flush: the first glyph, not the ghost's box, lines up with the title;
                // the hover fill may stand out to the left (the ghost's px-2)
                .left(px(-8.))
                .h(px(28.))
                .flex()
                // A Markdown file has no icon.
                .when(doc.icon.is_none() && !self.markdown, |d| {
                    d.child(
                        meta_entry(
                            "add-doc-icon",
                            "smile-plus",
                            crate::settings::text("添加图标"),
                        )
                        .on_click(cx.listener(|e, _, window, cx| e.add_doc_icon(window, cx))),
                    )
                })
                .when(self.info.hidden, |d| {
                    d.child(
                        meta_entry(
                            "show-doc-info",
                            "doc-info",
                            crate::settings::text("展示文档信息"),
                        )
                        .on_click(cx.listener(|e, _, _, cx| e.show_info(cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// The 40×40 icon before the title, on the title's first baseline.
    pub(super) fn doc_icon_el(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ic = self.core.doc.icon.clone()?;
        let record = self.icon_ui.icon_bounds.clone();
        let open = matches!(
            self.menu,
            Some(Menu::Emoji {
                target: EmojiTarget::DocIcon,
                ..
            })
        );
        let ro = self.read_only;
        Some(
            div()
                .id("doc-icon")
                .relative()
                .flex_none()
                .size(px(40.))
                // (55.25 line − 40) / 2: the glyphs share a baseline.
                .mt(px(7.625))
                .mr(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .text_size(px(theme::title().size))
                .line_height(px(40.))
                .child(ic)
                .child(
                    canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .when(!ro, |d| {
                    d.cursor_default()
                        .when(open, |d| d.bg(Theme::fill_hover()))
                        .hover(|s| s.bg(Theme::fill_hover()))
                        .when(!open, |d| d.tip(crate::settings::text("更换图标"), None))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, window, cx| {
                                cx.stop_propagation();
                                e.toggle_emoji_picker(EmojiTarget::DocIcon, window, cx);
                            }),
                        )
                })
                .into_any_element(),
        )
    }
}
