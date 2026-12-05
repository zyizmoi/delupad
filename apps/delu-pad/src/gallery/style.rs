//! The gallery's shorthands: short forwards to the design system's components (`crate::design`) and
//! the sizes and colours its pages lay out, so a page reads as the piece it shows.

use crate::design::{
    Badge, Button, ButtonSize, Checkbox, Field, FieldSize, Label, MenuItem, MenuLabel,
    MenuSeparator, Switch, chip, color, geo,
};
use gpui::*;

/// The gallery's palette under the names its pages use (the app's `Theme` methods), drawn from the
/// design system's semantic colours.
pub struct Theme;
impl Theme {
    pub fn text() -> Hsla {
        color::foreground()
    }
}

/// Body text: text-sm (14 / 20).
pub fn text_sm() -> f32 {
    geo().text
}
/// Small text: text-xs (12 / 16).
pub fn text_xs() -> f32 {
    geo().text_xs
}

/// Grid lines (`border`).
pub fn line() -> Hsla {
    color::border()
}

/// Slots 10–19: 飞书's deeper row, (fill, text): 飞书多维表格's option palette as files store its
/// slots (4cf23b9). The design system's chips cover the first ten only, so these keep their values.
const DEEPER: [(u32, u32); 10] = [
    (0xbacefd, 0x0c296e),
    (0xb7edb1, 0x124b0c),
    (0xf8e6ab, 0x5c3a00),
    (0xfed4a4, 0x6f3604),
    (0xfbbfbc, 0x7a1512),
    (0xf9aed9, 0x6c0d47),
    (0xcdb2fa, 0x3a1b85),
    (0xa9efe6, 0x06443c),
    (0xb1e8fc, 0x0a4563),
    (0xdee0e3, 0x1f2329),
];
/// How many option colours there are.
pub const SLOTS: usize = 20;

/// An option colour, (fill, text): the design system's chips (blue, lime, yellow, orange, rose, pink,
/// purple, cyan, sky, neutral) in the order of 飞书's slots that files store.
pub fn tag_colors(slot: u8) -> (Hsla, Hsla) {
    match slot as usize % SLOTS {
        s @ 0..9 => chip::colors(s),
        9 => chip::neutral(),
        s => {
            let (bg, fg) = DEEPER[s - 10];
            (crate::theme::c(bg), crate::theme::c(fg))
        }
    }
}

/// A select option's tag (`design::Badge` in the slot's colours).
pub fn tag(name: &str, slot: u8) -> Badge {
    // the design system's ten chips; the deeper row files may also hold keeps 飞书's fills
    match slot as usize % SLOTS {
        s @ 0..10 => Badge::chip(name.to_string(), s),
        _ => Badge::colored(name.to_string(), tag_colors(slot)),
    }
}

/// A 人员 chip: initial in a circle, then the name, on a `secondary` pill.
pub fn person(name: &str, slot: u8) -> Div {
    let (bg, fg) = tag_colors(slot);
    let initial: String = name
        .chars()
        .next()
        .map(|ch| ch.to_string())
        .unwrap_or_default();
    div()
        .flex_none()
        .h(px(22.))
        .pl(px(2.))
        .pr(px(8.))
        .rounded_full()
        .bg(color::secondary())
        .flex()
        .items_center()
        .gap(px(4.))
        .child(
            div()
                .size(px(18.))
                .rounded_full()
                .bg(bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .text_color(fg)
                .child(initial),
        )
        .child(
            div()
                .text_size(px(text_xs()))
                .text_color(Theme::text())
                .whitespace_nowrap()
                .child(crate::ui::ui_text(name.to_string())),
        )
}

/// A 关联 chip: the linked record's title, a grey badge.
pub fn link_chip(title: &str) -> Badge {
    Badge::new(title.to_string())
}

/// The checkbox (`design::Checkbox`).
pub fn checkbox(on: bool) -> Checkbox {
    Checkbox::new(on)
}

/// A rule between menu sections (`design::MenuSeparator`).
pub fn menu_rule() -> MenuSeparator {
    MenuSeparator::new()
}

/// A small heading over a group of menu rows (`design::MenuLabel`).
pub fn menu_title(s: impl Into<SharedString>) -> MenuLabel {
    MenuLabel::new(s)
}

/// A row of a menu or a picking list, filled by the caller (`design::MenuItem` without a label).
pub fn menu_row(id: impl Into<ElementId>) -> MenuItem {
    MenuItem::new(id)
}
pub fn list_row(id: impl Into<ElementId>) -> MenuItem {
    MenuItem::new(id)
}

/// A menu line: glyph, label (`design::MenuItem`).
pub fn menu_item(
    id: impl Into<ElementId>,
    glyph: &str,
    label: impl Into<SharedString>,
    danger: bool,
) -> MenuItem {
    MenuItem::new(id)
        .icon(glyph.to_string())
        .label(label)
        .destructive(danger)
}

pub fn primary_btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::primary(id).label(label)
}
pub fn plain_btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::outline(id).label(label)
}
/// A calm button: glyph and text, toolbar height.
pub fn ghost_btn(id: impl Into<ElementId>, glyph: &str, label: impl Into<SharedString>) -> Button {
    Button::ghost(id).icon(glyph.to_string()).label(label)
}

/// A toolbar tool (字段配置, 筛选…): its glyph; in use, its count beside it on `muted`.
pub fn tool_btn(id: impl Into<ElementId>, glyph: &str, n: usize) -> Button {
    let b = Button::ghost(id)
        .icon(glyph.to_string())
        .has_popup()
        .selected(n > 0);
    if n > 0 {
        b.label(format!("{n}")).px(px(6.))
    } else {
        b
    }
}

/// A small field in a menu or panel (a search box, a value): h-8.
pub fn input_box(id: impl Into<ElementId>) -> Field {
    Field::new(id).sized(FieldSize::Sm)
}
/// A form field: h-9.
pub fn field_box(id: impl Into<ElementId>) -> Field {
    Field::new(id)
}
/// A form field's label.
pub fn field_label(s: impl Into<SharedString>) -> Label {
    Label::new(s)
}

pub fn switch(on: bool, enabled: bool) -> Switch {
    Switch::new(on).disabled(!enabled)
}

/// A select-like box around anything (a glyph and a name, tags), with a chevron.
pub fn pick_box(id: impl Into<ElementId>, body: Div) -> Field {
    Field::select(id)
        .sized(FieldSize::Sm)
        .child(body.flex_1().min_w_0().overflow_hidden())
}
/// A `pick_box` showing a value.
pub fn select_box(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Field {
    Field::select_value(id, label)
}

/// A popover's heading (筛选, 排序, 填色).
pub fn panel_title(s: impl Into<SharedString>) -> Label {
    Label::new(s)
}

/// The ✕ that drops a line from a panel.
pub fn close_btn(id: impl Into<ElementId>) -> Button {
    Button::ghost(id).icon("x").sized(ButtonSize::Xs)
}

/// A colour swatch to pick (the option colours, 填色), `size` square: picked, a `ring` round it
/// (`design::Swatch`).
pub fn swatch(
    id: impl Into<ElementId>,
    fill: Hsla,
    size: f32,
    picked: bool,
) -> crate::design::Swatch {
    crate::design::Swatch::new(id, fill)
        .sized(size)
        .selected(picked)
}
