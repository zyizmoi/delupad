pub use crate::theme::{BlockMetrics, MONO_FONT, TITLE, c, ca, craft, rgbaf, ta};
pub use crate::theme::{DOC_UI_FONT, ui_family};
pub use crate::themes::doc_len;
/// The active theme's resolved style (themes.rs).
pub fn style() -> &'static crate::themes::Style {
    crate::themes::active()
}
/// Body text at 外观 › 正文字号 (`themes::doc_len`), like every type metric below.
pub fn body_size() -> f32 {
    crate::delu_mobile::metrics::current_scale()
        .map_or_else(|| doc_len(style().num("page.size")), |t| doc_len(t.prose))
}
pub fn body_line() -> f32 {
    crate::delu_mobile::metrics::current_scale().map_or_else(
        || doc_len(style().num("page.line")),
        |t| doc_len(t.prose_line),
    )
}
pub fn block_gap() -> f32 {
    crate::delu_mobile::metrics::current_scale()
        .map_or_else(|| style().num("p.gap"), |t| t.spacing.para)
}
fn h(level: u8) -> u8 {
    level.clamp(1, 9)
}
/// The style keys of each heading level, written out so the paint path does not format a key
/// per call (A06-13). Index: level 1–9, then [`HKey`].
const HEADING_KEYS: [[&str; 7]; 9] = [
    [
        "h1.size",
        "h1.line",
        "h1.mt",
        "h1.mb",
        "h1.weight",
        "h1.font",
        "h1.color",
    ],
    [
        "h2.size",
        "h2.line",
        "h2.mt",
        "h2.mb",
        "h2.weight",
        "h2.font",
        "h2.color",
    ],
    [
        "h3.size",
        "h3.line",
        "h3.mt",
        "h3.mb",
        "h3.weight",
        "h3.font",
        "h3.color",
    ],
    [
        "h4.size",
        "h4.line",
        "h4.mt",
        "h4.mb",
        "h4.weight",
        "h4.font",
        "h4.color",
    ],
    [
        "h5.size",
        "h5.line",
        "h5.mt",
        "h5.mb",
        "h5.weight",
        "h5.font",
        "h5.color",
    ],
    [
        "h6.size",
        "h6.line",
        "h6.mt",
        "h6.mb",
        "h6.weight",
        "h6.font",
        "h6.color",
    ],
    [
        "h7.size",
        "h7.line",
        "h7.mt",
        "h7.mb",
        "h7.weight",
        "h7.font",
        "h7.color",
    ],
    [
        "h8.size",
        "h8.line",
        "h8.mt",
        "h8.mb",
        "h8.weight",
        "h8.font",
        "h8.color",
    ],
    [
        "h9.size",
        "h9.line",
        "h9.mt",
        "h9.mb",
        "h9.weight",
        "h9.font",
        "h9.color",
    ],
];

#[derive(Clone, Copy)]
enum HKey {
    Size,
    Line,
    Mt,
    Mb,
    Weight,
    Font,
    Color,
}

/// The key of `prop` for heading `level` (clamped to 1–9).
fn hkey(level: u8, prop: HKey) -> &'static str {
    HEADING_KEYS
        .get(usize::from(h(level)) - 1)
        .and_then(|row| row.get(prop as usize))
        .copied()
        .unwrap_or("h1.size")
}

pub fn heading_metrics(level: u8) -> BlockMetrics {
    let (s, l) = (style(), h(level));
    // phones and tablets: the 11.2 sizes for H2 and the spacing above it
    if let (2, Some(t)) = (l, crate::delu_mobile::metrics::current_scale()) {
        return BlockMetrics {
            size: doc_len(t.h2),
            line_height: doc_len(t.h2_line),
            mt: t.spacing.h2,
            mb: t.spacing.para,
        };
    }
    BlockMetrics {
        size: doc_len(s.num(hkey(l, HKey::Size))),
        line_height: doc_len(s.num(hkey(l, HKey::Line))),
        mt: s.num(hkey(l, HKey::Mt)),
        mb: s.num(hkey(l, HKey::Mb)),
    }
}
pub fn heading_weight(level: u8) -> gpui::FontWeight {
    gpui::FontWeight(style().num(hkey(level, HKey::Weight)))
}
pub fn heading_font(level: u8) -> &'static str {
    crate::themes::doc_font(hkey(level, HKey::Font))
}
pub fn heading_color(level: u8) -> Option<gpui::Hsla> {
    style().color(hkey(level, HKey::Color))
}
/// The page title.
pub fn title() -> BlockMetrics {
    if let Some(t) = crate::delu_mobile::metrics::current_scale() {
        return BlockMetrics {
            size: doc_len(t.title),
            line_height: doc_len(t.title_line),
            mt: 0.,
            mb: 0.,
        };
    }
    BlockMetrics {
        size: doc_len(style().num("title.size")),
        line_height: doc_len(style().num("title.line")),
        mt: 0.,
        mb: 0.,
    }
}
/// Document text's family: 外观 › 文档字体 when the reader picked one, else the
/// theme's. UI fonts stay the system's.
pub fn body_font() -> &'static str {
    crate::themes::doc_font("page.font")
}
/// The page title's family.
pub fn title_font() -> &'static str {
    crate::themes::doc_font("title.font")
}
/// Document colour tokens: a theme file may override any of them by name
/// (docs/architecture/THEMES.md); otherwise they come from the base style.
macro_rules! tokens {
    ($($n:ident),* $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy)]
        enum Tok { $($n),* }
        /// Names a theme file uses for the colour tokens, in index order.
        pub const TOKENS: &[&str] = &[$(stringify!($n)),*];
        /// The base style's value of token `i`.
        pub fn base_color(i: usize, feishu: bool) -> gpui::Hsla {
            const ALL: &[(fn() -> gpui::Hsla, fn() -> gpui::Hsla)] = &[$((crate::feishu_theme::Theme::$n, crate::theme::Theme::$n)),*];
            if feishu { (ALL[i].0)() } else { (ALL[i].1)() }
        }
        pub struct Theme;
        impl Theme {
            $(pub fn $n() -> gpui::Hsla { crate::themes::color(Tok::$n as usize).unwrap_or_else(|| base_color(Tok::$n as usize, crate::settings::feishu())) })*
        }
    };
}
tokens!(
    text,
    text_caption,
    text_placeholder,
    block_placeholder,
    text_disabled,
    text_code,
    link,
    link_hover,
    primary,
    primary_500,
    primary_fill_1,
    bg_body,
    bg_overlay,
    line_divider,
    line_border,
    fill_hover,
    fill_hover_strong,
    fill_pressed,
    fill_turninto_active,
    selection,
    block_hover,
    block_selected,
    handle_active,
    size_cell,
    size_cell_border,
    size_cell_active,
    size_cell_disabled,
    swatch_border,
    block_bg_area,
    todo_done,
    shadow,
    code_hover_ring,
    quote_bar,
    caret,
    pinned,
    table_header,
    table_line,
    table_bar_hover,
    table_bar_selected,
    danger_bar,
    danger_cell,
    danger,
    window,
    sidebar_text,
    sidebar_hover,
    sidebar_selected,
    sidebar_section,
    button_border,
    code_chip,
    code_chip_border,
    code_bg,
    code_gutter,
    code_gutter_line,
    code_border,
    code_line_number,
    caption,
    menu_highlight,
    popover_bg,
    separator_dots,
    todo_box,
    code_text,
);
fn hue(name: &str) -> &str {
    name.strip_prefix("light-")
        .or_else(|| name.strip_prefix("medium-"))
        .unwrap_or(name)
}
pub fn text_color(name: &str) -> Option<gpui::Hsla> {
    style().palette("color", name).or_else(|| {
        if crate::settings::feishu() {
            crate::feishu_theme::text_color(name)
        } else {
            crate::theme::text_color(name)
        }
    })
}
pub fn bg_color(name: &str) -> Option<gpui::Hsla> {
    style().palette("highlight", name).or_else(|| {
        if crate::settings::feishu() {
            crate::feishu_theme::bg_color(name)
        } else {
            crate::theme::bg_color(name)
        }
    })
}
pub fn block_bg(name: &str) -> Option<gpui::Hsla> {
    style().palette("background", name).or_else(|| {
        if crate::settings::feishu() {
            crate::feishu_theme::block_bg(name)
        } else {
            crate::theme::block_bg(name)
        }
    })
}
pub fn bg_swatch(name: &str) -> Option<gpui::Hsla> {
    if crate::settings::feishu() {
        crate::feishu_theme::bg_swatch(name)
    } else {
        crate::theme::bg_swatch(name)
    }
}
pub fn callout_bg(name: &str) -> Option<gpui::Hsla> {
    style().palette("callout", name).or_else(|| {
        if crate::settings::feishu() {
            crate::feishu_theme::callout_bg(name)
        } else {
            crate::theme::callout_bg(name)
        }
    })
}
pub fn callout_border(name: &str) -> Option<gpui::Hsla> {
    style().palette("border", hue(name)).or_else(|| {
        if crate::settings::feishu() {
            crate::feishu_theme::callout_border(name)
        } else {
            crate::theme::callout_border(name)
        }
    })
}
pub fn callout_border_swatch(name: &str) -> Option<gpui::Hsla> {
    if crate::settings::feishu() {
        crate::feishu_theme::callout_border_swatch(name)
    } else {
        crate::theme::callout_border_swatch(name)
    }
}

pub fn mono_font() -> &'static str {
    style().font("pre.font")
}

impl Theme {
    pub fn icon() -> gpui::Hsla {
        if crate::theme::dark() {
            Self::text_code()
        } else {
            crate::theme::Theme::icon()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A06-13: the written-out heading keys are the ones the formatted names gave.
    #[test]
    fn heading_keys_match_their_names() {
        let props = [
            (HKey::Size, "size"),
            (HKey::Line, "line"),
            (HKey::Mt, "mt"),
            (HKey::Mb, "mb"),
            (HKey::Weight, "weight"),
            (HKey::Font, "font"),
            (HKey::Color, "color"),
        ];
        for level in 0..=12u8 {
            for (k, name) in props {
                assert_eq!(hkey(level, k), format!("h{}.{name}", h(level)));
            }
        }
    }

    /// The selection is the design's neutral `--sel` on the Feishu base too (#22).
    #[test]
    fn selection_is_the_neutral_sel_fill() {
        let sel = crate::delu_theme::color(crate::delu_theme::Token::Sel);
        assert_eq!(Theme::selection(), sel);
        assert_eq!(Theme::block_selected(), sel);
    }
}
