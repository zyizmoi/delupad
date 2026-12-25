//! Delupad's design system: shadcn/ui (MIT),
//! **Nova's colours** — the Neutral theme, fields on a hairline, `accent` under the pointer, `muted`
//! for what is selected — on **Vega's geometry**: 36pt controls at 8pt corners, 8pt menus over 6pt
//! rows of 32, popovers padded 16, a 40pt table head over 8pt cell padding; all corners hang off one
//! base radius, `R`. Popovers and cards take **affectUI's edge** (MIT, github.com/flohoeller/affectui;
//! `shadow::popover`, `shadow::frame`): one 0.5pt ring and a soft drop, not shadcn's 1px ring over a
//! shadow.
//!
//! Tokens live here; the components built from them in the submodules,
//! all of them live in the 组件库 panel (`crate::gallery`, `delu-pad --components`). Every token reads `theme::dark()` when called.
//! shadcn's colours are OKLCH; the hex here is their sRGB.

// A token set: the whole of it is kept, ahead of the components that will use each token.

#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: the destructive, chip and closable badges are drawn by desktop screens"
    )
)]
pub mod badge;
mod base;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: the Lg button size and optical label belong to desktop chrome"
    )
)]
pub mod button;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: the Card component belongs to the desktop gallery"
    )
)]
pub mod card;
pub mod chrome;
#[cfg(test)]
mod chrome_tests;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: desktop forms draw the Swatch, Slider and disabled control states"
    )
)]
pub mod control;
pub mod dialog;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: desktop forms use these text-field states; the browser uses its own markup"
    )
)]
pub mod field;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: the desktop focus ring picks and disabled states"
    )
)]
pub mod focus;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: browser menu rows do not need the desktop glyph inset"
    )
)]
pub mod measure;
pub mod menu;
pub mod motion;
pub mod paper;
pub mod scroll;
pub mod scrubber;
pub mod title_travel;
#[cfg_attr(
    all(target_arch = "wasm32", not(feature = "dev-seed")),
    expect(
        dead_code,
        reason = "native-only: the desktop toast draws its own close button"
    )
)]
pub mod toast;
#[cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: the desktop toolbar sizes and block handle are not drawn in the browser"
    )
)]
pub mod toolbar;

// The library's surface, whether or not every piece has a caller yet.
#[allow(unused_imports)]
pub use badge::{Badge, Kbd, KbdGroup};
#[allow(unused_imports)]
pub use base::icon;
#[allow(unused_imports)]
pub use button::{Button, ButtonSize, ButtonVariant};
#[allow(unused_imports)]
pub use card::{Card, Item, Separator};
#[allow(unused_imports)]
pub use control::{Checkbox, Radio, Segment, Segmented, Slider, Swatch, Switch};
#[allow(unused_imports)]
pub use dialog::{Dialog, DialogFocus, scrim};
#[allow(unused_imports)]
pub use field::{Field, FieldSize, Label, Textarea};
pub use menu::{
    Align, MenuItem, MenuLabel, MenuSeparator, Popover, beside, beside_in, hang, room, set_modal,
    sub_hover, sub_move, submenu_area,
};
#[allow(unused_imports)]
pub use scroll::ScrollBar;
#[allow(unused_imports, reason = "SCRUBBER_H_COMPACT is used by render tests")]
pub use scrubber::{
    SCRUBBER_H, SCRUBBER_H_COMPACT, ScrubTick, Scrubber, fraction_for_index, nearest_tick,
};
#[allow(unused_imports)]
pub use toast::{Toast, ToastTone};
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
pub use toolbar::ToggleSize;
pub use toolbar::{ButtonGroup, ButtonGroupSeparator, Toggle, Toolbar};

use crate::delu_theme::{self as delu, Token};
use crate::theme::dark;
use gpui::{
    BoxShadow, Div, ElementId, Hsla, InteractiveElement, Stateful, Styled, div, point, px, rgb,
};

/// A list of rows inside a form or panel: a menu's surface without its float, on a 0.5pt `border` ring.
pub fn inset_list(id: impl Into<ElementId>) -> Stateful<Div> {
    let g = geo();
    div()
        .id(id)
        .py(px(g.menu_pad))
        .rounded(px(g.menu_r))
        .bg(color::popover())
        .flex()
        .flex_col()
        .shadow(vec![shadow::ring(color::border(), 0.5)])
}

fn hex(v: u32) -> Hsla {
    rgb(v).into()
}
/// `light` in the light look, `dark` in the dark one.
fn pick(light: u32, dark_v: u32) -> Hsla {
    hex(if dark() { dark_v } else { light })
}
/// `c / a` in Tailwind: the colour at an opacity.
pub fn alpha(mut h: Hsla, a: f32) -> Hsla {
    h.a *= a;
    h
}

/// Semantic colours: shadcn's theme variables, filled with Delupad's paper-and-ink tokens
/// (`crate::delu_theme`, design/design-notes.md section 3). The names stay shadcn's so a theme is a table swap.
///
/// One change for shadcn's dark look: its page is 0.145 and its popovers 0.205, but Delupad's dark
/// page is lighter (#1c1c1c), so popovers and cards go one step up (0.269) and `accent`, drawn on
/// them, with them (0.371, shadcn's own dark accent on its site).
pub mod color {
    use super::{Token, alpha, delu, pick};
    use crate::theme::dark;
    use gpui::Hsla;

    /// Body text, labels, header names.
    pub fn foreground() -> Hsla {
        delu::color(Token::Ink)
    }
    /// The page under everything: the note's own ground.
    pub fn background() -> Hsla {
        crate::theme::Theme::bg_body()
    }
    pub fn popover() -> Hsla {
        delu::color(Token::Raised)
    }
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the browser uses theme tokens directly for card fills"
        )
    )]
    pub fn card() -> Hsla {
        popover()
    }
    pub fn primary() -> Hsla {
        delu::color(Token::Ink)
    }
    pub fn primary_foreground() -> Hsla {
        delu::color(Token::Paper)
    }
    pub fn secondary() -> Hsla {
        delu::color(Token::Paper3)
    }
    pub fn secondary_foreground() -> Hsla {
        delu::color(Token::Ink)
    }
    /// What is selected.
    pub fn muted() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// Captions, icons, row numbers.
    pub fn muted_foreground() -> Hsla {
        delu::color(Token::Ink3)
    }
    /// Placeholders: shadcn's `muted-foreground`.
    pub fn placeholder() -> Hsla {
        muted_foreground()
    }
    /// Under the pointer; a ghost button that is on.
    pub fn accent() -> Hsla {
        delu::color(Token::Paper3)
    }
    /// A ghost button under the pointer on a raised surface in the dark (white 6%, ours: there
    /// shadcn's `muted/50` would be the surface itself, and `accent`, #404040, is its "on"); `accent`
    /// in the light.
    pub fn accent_hover() -> Hsla {
        accent()
    }
    pub fn accent_foreground() -> Hsla {
        delu::color(Token::Ink)
    }
    /// oklch(0.577 0.245 27.325) / oklch(0.704 0.191 22.216).
    pub fn destructive() -> Hsla {
        pick(0xe7000b, 0xff6467)
    }
    /// A destructive row or button: `destructive/10`, `/20` in the dark.
    pub fn destructive_soft() -> Hsla {
        alpha(destructive(), if dark() { 0.2 } else { 0.1 })
    }
    /// A destructive button under the pointer: `destructive/20`, `/30` in the dark.
    pub fn destructive_hover() -> Hsla {
        alpha(destructive(), if dark() { 0.3 } else { 0.2 })
    }
    pub fn border() -> Hsla {
        delu::color(Token::Rule)
    }
    pub fn input() -> Hsla {
        delu::color(Token::Rule3)
    }
    /// The keyboard's and the selection's mark.
    pub fn ring() -> Hsla {
        delu::color(Token::Focus)
    }

    /// A field's fill: `input/30` in the dark; in the light shadcn's is transparent over a white
    /// ground, drawn here as that white (GPUI paints a shadow under the box as well as round it,
    /// so a transparent field with shadow-xs would show it through).
    pub fn field() -> Hsla {
        delu::color(Token::Raised)
    }
    /// A field under the pointer: `input/50` in the dark, nothing otherwise.
    pub fn field_hover() -> Hsla {
        field()
    }
    /// `muted/50`: a table row under the pointer.
    pub fn muted_half() -> Hsla {
        alpha(muted(), 0.5)
    }
    /// `primary/80`: the primary button under the pointer.
    pub fn primary_hover() -> Hsla {
        alpha(primary(), 0.8)
    }
    /// The secondary button under the pointer: `secondary` mixed 5% toward `foreground`.
    pub fn secondary_hover() -> Hsla {
        let mut h = secondary();
        h.l = h.l * 0.95 + foreground().l * 0.05;
        h
    }
    /// `--focus`: the ring round a control with the keyboard on it (2 px, solid, no fade).
    pub fn focus_ring() -> Hsla {
        ring()
    }
    /// An off switch's track: `input`, `input/80` in the dark.
    pub fn switch_off() -> Hsla {
        input()
    }
    /// A disabled control's text.
    pub fn disabled() -> Hsla {
        alpha(muted_foreground(), 0.5)
    }
    /// `--scrim` under a dialog (ink at 28%, 50% in the dark).
    pub fn overlay() -> Hsla {
        crate::delu_palette::scrim_color()
    }
}

/// The option colours of 单选 / 多选 (shadcn has none; ours): Tailwind's 200 fill under its 800
/// text, its 950 at 60% under the 400 / 500 in the dark.
#[cfg_attr(
    all(target_arch = "wasm32", not(feature = "dev-seed")),
    expect(
        dead_code,
        reason = "native-only: the chip palette colours desktop gallery rows; the browser reads theme tokens"
    )
)]
pub mod chip {
    use super::{alpha, dark, hex};
    use gpui::Hsla;

    /// (light fill, light text, dark fill, dark fill opacity, dark text)
    pub struct Chip(pub u32, pub u32, pub u32, pub f32, pub u32);
    pub const BLUE: Chip = Chip(0xbedbff, 0x193cb8, 0x162456, 0.6, 0x8ec5ff);
    pub const LIME: Chip = Chip(0xd8f999, 0x3c6300, 0x192e03, 0.6, 0x7ccf00);
    pub const YELLOW: Chip = Chip(0xfff085, 0x894b00, 0x432004, 0.6, 0xf0b100);
    pub const ORANGE: Chip = Chip(0xffd6a7, 0x9f2d00, 0x441306, 0.6, 0xff6900);
    // rose-400 in the dark, not the 500 (#ff2056 read 4.4:1 on its fill), the same hue
    pub const ROSE: Chip = Chip(0xffccd3, 0xa50036, 0x4d0218, 0.6, 0xff637e);
    pub const PINK: Chip = Chip(0xfccee8, 0xa3004c, 0x510424, 0.6, 0xfb64b6);
    pub const PURPLE: Chip = Chip(0xe9d4ff, 0x6e11b0, 0x3c0366, 0.6, 0xc27aff);
    pub const CYAN: Chip = Chip(0xa2f4fd, 0x005f78, 0x053345, 0.6, 0x00d3f2);
    pub const SKY: Chip = Chip(0xb8e6fe, 0x00598a, 0x052f4a, 0.6, 0x00bcff);
    pub const ALL: [&Chip; 9] = [
        &BLUE, &LIME, &YELLOW, &ORANGE, &ROSE, &PINK, &PURPLE, &CYAN, &SKY,
    ];

    /// The `i`th colour (0–8), (fill, text).
    pub fn colors(i: usize) -> (Hsla, Hsla) {
        let c = ALL[i];
        if dark() {
            (alpha(hex(c.2), c.3), hex(c.4))
        } else {
            (hex(c.0), hex(c.1))
        }
    }
    /// The grey option: `secondary` under `muted-foreground`.
    /// In the light its text a step darker than `muted-foreground` (#737373 read 4.35:1 on `secondary`).
    pub fn neutral() -> (Hsla, Hsla) {
        (
            super::color::secondary(),
            if dark() {
                super::color::muted_foreground()
            } else {
                hex(0x6b6b6b)
            },
        )
    }
}

/// A menu's width: one of three, as shadcn sets each DropdownMenuContent by hand (`w-56`, `w-64`,
/// `w-72`), never its content's, so a menu is as wide in every language. A label too long is cut
/// with an ellipsis; a description wraps to two lines.
pub mod menu_w {
    /// Row and context menus, submenus, short pickers.
    pub const SM: f32 = 224.;
    /// Menus whose rows carry a description or a shortcut, and the editor's block menus.
    pub const MD: f32 = 256.;

    /// A width at the system's text size: a menu grows with its text so a label stays whole,
    /// and never past the window (Android's font scale, up to 200 %).
    pub fn scaled(w: f32) -> f32 {
        (w * crate::themes::system_text_scale()).min(super::menu::room_w())
    }
}

/// Corner radii: the mockups' scale (`--r-xs` to `--r-lg`, the phone sheet's 22, and the pill). Every
/// library corner is one of these steps (the old `R` ladder of 8 / 10 / 12 / 16 / 20 is gone).
pub mod radius {
    /// Key caps, anchors, checkboxes.
    pub const XS: f32 = 4.;
    /// Buttons, fields, rows, glyph tiles.
    pub const SM: f32 = 6.;
    /// Callouts, menus, the open note.
    pub const MD: f32 = 10.;
    /// The palette, dialogs, cards, toasts.
    pub const LG: f32 = 14.;
    /// The phone sheet's top corners.
    #[expect(
        dead_code,
        reason = "documented top-corner radius; the phone sheet uses it"
    )]
    pub const XL: f32 = 22.;
    /// Badges and switches (`rounded-4xl` / `rounded-full`).
    pub const PILL: f32 = 999.;
}

/// Type sizes (Tailwind's text-sm / text-xs).
pub mod text {
    pub const SM: f32 = 14.;
    pub const SM_LINE: f32 = 20.;
    pub const XS: f32 = 12.;
    pub const XS_LINE: f32 = 16.;
    /// Menus: the UI's 13 (DESIGN.md §4).
    pub const MENU: f32 = 13.;
    pub const MENU_LINE: f32 = 18.;
}

/// The geometry every component sizes itself by.
pub struct Geo {
    /// Body text and its small size.
    pub text: f32,
    pub text_xs: f32,
    /// Buttons: height, corners, side padding; the small (h-8) one.
    pub button_h: f32,
    pub button_r: f32,
    pub button_px: f32,
    pub button_sm_h: f32,
    /// Form fields and select triggers; the small ones (search boxes, panel values).
    pub field_h: f32,
    pub field_r: f32,
    pub field_sm_h: f32,
    pub field_sm_r: f32,
    pub field_px: f32,
    /// Multi-line boxes.
    pub area_r: f32,
    pub area_pad: f32,
    /// Menus: corners, padding; rows: height, corners, side padding, icon gap; a rule's inset.
    pub menu_r: f32,
    pub menu_pad: f32,
    pub menu_row_h: f32,
    pub menu_row_r: f32,
    pub menu_row_px: f32,
    pub menu_gap: f32,
    pub rule_inset: f32,
    /// Popovers holding a form: padding, gap between fields, a label over its field.
    pub popover_pad: f32,
    pub popover_gap: f32,
    /// Between the lines of a filter / sort panel.
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "dev-seed")),
        expect(
            dead_code,
            reason = "native-only: the browser's filter and sort panels do not use this geometry"
        )
    )]
    pub panel_gap: f32,
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "dev-seed")),
        expect(
            dead_code,
            reason = "native-only: the browser's filter and sort panels do not use this geometry"
        )
    )]
    pub label_gap: f32,
    /// Between a settings page's sections (a caption and its card): shadcn's settings forms, `gap-8`.
    pub section_gap: f32,
    /// Dialogs: corners, padding, the gap between header, body and footer.
    pub dialog_r: f32,
    pub dialog_pad: f32,
    pub dialog_gap: f32,
    /// Badges (option tags).
    pub badge_h: f32,
    pub badge_r: f32,
    pub badge_px: f32,
    pub checkbox: f32,
    pub checkbox_r: f32,
    pub switch_w: f32,
    pub switch_h: f32,
    pub thumb: f32,
    /// Toolbar buttons and icon buttons; their corners.
    pub tool_h: f32,
    /// A segmented control: height, inner padding, corners.
    pub seg_h: f32,
    pub seg_pad: f32,
    pub seg_r: f32,
    /// Cards in a page; a line in one (`Item`): least height, padding.
    pub card_r: f32,
    pub item_px: f32,
    pub item_py: f32,
    /// Toasts: corners and padding; tooltips: corners and padding.
    pub toast_r: f32,
    pub toast_px: f32,
    pub toast_py: f32,
    pub tip_r: f32,
    pub tip_px: f32,
    pub tip_py: f32,
}

/// The base radius (`--radius`, 0.625rem). Vega's corners all hang off it — `rounded-sm` R−4,
/// `rounded-md` R−2, `rounded-lg` R, `rounded-xl` R+4. To round the look (wanted in time), move a
/// component up a step, as Maia does (`R - 2.` → `R + 2.`), keeping inner = outer − padding; raising
/// `R` only scales every corner alike.
// Experiment 2026-11-23 (maintainer): R 12 with continuous corners (GPUI patch 0047); 14 tried first.
pub const R: f32 = radius::MD;

/// Vega's sizes (style-vega.css, measured on ui.shadcn.com/create): 36pt controls at `rounded-md`,
/// px-2.5; menus `rounded-md` p-1 over `rounded-sm` rows of px-2 py-1.5; popovers p-4 gap-4; dialogs
/// `rounded-xl` p-6 gap-6; tables h-10 heads over p-2 cells; cards `rounded-xl`.
pub const G: Geo = Geo {
    text: text::SM,
    text_xs: text::XS,
    button_h: 28.,
    button_r: radius::SM,
    button_px: 10.,
    button_sm_h: 28.,
    field_h: 34.,
    field_r: radius::SM,
    field_sm_h: 28.,
    field_sm_r: radius::SM,
    field_px: 10.,
    area_r: radius::SM,
    area_pad: 10.,
    menu_r: radius::MD,
    menu_pad: 4.,
    menu_row_h: 32.,
    menu_row_r: radius::SM,
    menu_row_px: 8.,
    menu_gap: 8.,
    rule_inset: 12.,
    popover_pad: 16.,
    popover_gap: 16.,
    panel_gap: 8.,
    label_gap: 8.,
    section_gap: 32.,
    dialog_r: radius::LG,
    dialog_pad: 24.,
    dialog_gap: 24.,
    badge_h: 20.,
    badge_r: radius::PILL,
    badge_px: 8.,
    checkbox: 16.,
    checkbox_r: radius::XS,
    switch_w: 30.,
    switch_h: 18.,
    thumb: 14.,
    tool_h: 28.,
    seg_h: 36.,
    seg_pad: 3.,
    seg_r: radius::MD,
    card_r: radius::LG,
    item_px: 16.,
    item_py: 14.,
    toast_r: radius::LG,
    toast_px: 16.,
    toast_py: 16.,
    tip_r: radius::SM,
    tip_px: 12.,
    tip_py: 6.,
};

/// The geometry (a function, so a later density or step-up can choose).
pub fn geo() -> &'static Geo {
    &G
}

/// Shadows: the notes' two levels and nothing else (design-notes section 4). `note` is the whisper under the open
/// note, a segment that is on and a card at rest (`--shadow-note`); `pop` is the one soft shadow of every transient
/// layer (`--shadow-pop`: the palette, menus, popovers, dialogs, a sheet, a toast, a dragged block). A floating
/// surface also gets its 1 px `--rule-2` edge (`popover`, `frame`), as the mockups' `border`. The one
/// exception is `sticky`, a frozen column's edge, which is function and not elevation.
pub mod shadow {
    use super::*;

    /// A shadow as the design writes it (CSS: `0 y blur spread`). CSS spreads an edge over `blur`,
    /// a Gaussian of half that; GPUI takes `blur_radius` as the Gaussian itself, so it gets half.
    fn s(c: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
        BoxShadow {
            color: c,
            offset: point(px(0.), px(y)),
            blur_radius: px(blur / 2.),
            spread_radius: px(spread),
            inset: false,
        }
    }
    fn ink(l: f32, c: f32, h: f32, a: f32) -> Hsla {
        let mut x = delu::Oklch::pct(l, c, h).to_hsla();
        x.a = a;
        x
    }
    /// A ring of `c`, `w` wide, drawn by the shadow.
    pub fn ring(c: Hsla, w: f32) -> BoxShadow {
        s(c, 0., 0., w)
    }
    /// The 1 px edge of a floating surface (`border: 1px solid var(--rule-2)`).
    fn edge() -> BoxShadow {
        ring(delu::color(Token::Rule2), 1.)
    }
    /// `--shadow-note`: `0 1px 2px` on ink at 7% (40% on black in the dark).
    pub fn note() -> Vec<BoxShadow> {
        vec![if dark() {
            s(ink(5., 0.01, 80., 0.4), 1., 2., 0.)
        } else {
            s(ink(21., 0.02, 70., 0.07), 1., 2., 0.)
        }]
    }
    /// `--shadow-pop`: `0 16px 40px -16px` on ink at 34% (70% in the dark). No edge: for a surface that draws its own border.
    pub fn pop() -> Vec<BoxShadow> {
        vec![if dark() {
            s(ink(5., 0.01, 80., 0.7), 16., 40., -16.)
        } else {
            s(ink(21., 0.02, 70., 0.34), 16., 40., -16.)
        }]
    }
    /// Fields and outline buttons have no shadow in the mockups.
    pub fn xs() -> Vec<BoxShadow> {
        vec![]
    }
    /// A surface at rest on its own face (file cards, the inline button, the app's icon): the note shadow.
    pub fn rest() -> Vec<BoxShadow> {
        note()
    }
    /// A loose sheet on a page (a folder page's document cards): the note shadow.
    pub fn sheet() -> Vec<BoxShadow> {
        note()
    }
    /// Around a window the app frames itself (`window_frame`), `room` wide: the pop shadow's ink.
    /// Its 16 px drop and 40 px blur would not fit the strip that resizes, so it sits even
    /// around the window at half the room, as Zed's does.
    pub fn window(room: f32) -> Vec<BoxShadow> {
        let mut v = pop();
        for shadow in &mut v {
            shadow.offset.y = px(0.);
            shadow.blur_radius = px(room / 2.);
            shadow.spread_radius = px(0.);
        }
        v
    }
    /// The note plane's left edge over the sidebar: nothing casts a shadow there.
    pub fn plane() -> Vec<BoxShadow> {
        vec![]
    }
    /// The picked segment of a segmented control (`.seg .is-on`): the note shadow.
    pub fn sm() -> Vec<BoxShadow> {
        note()
    }
    /// A card on a page and a table in one: the 1 px edge and the note shadow.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            dead_code,
            reason = "native-only: the browser shell does not draw cards or tables with this shadow"
        )
    )]
    pub fn frame() -> Vec<BoxShadow> {
        let mut v = vec![edge()];
        v.extend(note());
        v
    }
    /// Lifted for a moment (a toast, a card or row being dragged, the inline button under the pointer): the pop recipe.
    pub fn toast() -> Vec<BoxShadow> {
        popover()
    }
    /// Menus, popovers and floating panels: the 1 px edge and the pop shadow.
    pub fn popover() -> Vec<BoxShadow> {
        let mut v = vec![edge()];
        v.extend(pop());
        v
    }
    /// A dialog: the popover's edge and the same pop shadow.
    pub fn dialog() -> Vec<BoxShadow> {
        popover()
    }
}

#[cfg(test)]
mod shadow_tests {
    use super::shadow;
    use gpui::{TestAppContext, px};

    /// The menus' shadow is `0 16px 40px -16px` as CSS draws it: twice as soft, it lay 96 px below a
    /// menu instead of 49, over whatever was there.
    #[gpui::test]
    fn the_menus_shadow_is_as_soft_as_the_design_draws_it(_: &mut TestAppContext) {
        let pop = &shadow::pop()[0];
        assert_eq!((pop.offset.y, pop.spread_radius), (px(16.), px(-16.)));
        assert_eq!(pop.blur_radius, px(20.), "the Gaussian of a 40 px blur");
    }
}
