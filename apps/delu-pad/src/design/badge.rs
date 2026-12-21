//! Small marks (shadcn's `Badge`, `Kbd`): an option's tag, a key cap.

use super::base::{icon, label};
use super::{chip, color, geo};
use crate::theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

/// The one face stack for every key hint: the re-cut Delu Symbols face draws the symbols, and the
/// only explicit fallback is Geist Mono 500 for letters and digits. A platform cascade never
/// chooses a glyph or its advance, and the symbol's 0.6-em cell leaves the design's 1 px gap.
pub(crate) fn key_hint_font() -> Font {
    Font {
        family: theme::SYMBOL_FONT.into(),
        weight: FontWeight::MEDIUM,
        fallbacks: Some(FontFallbacks::from_fonts(vec![theme::MONO_FONT.into()])),
        ..Default::default()
    }
}

/// The width of `text` in the key hint face at the hint's size: what a key cap's text takes, for a
/// layout that must reserve room for it before it is drawn (the top bar's Check me).
pub(crate) fn key_hint_w(window: &Window, text: &str) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: key_hint_font(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(SharedString::from(text.to_owned()), px(10.), &[run], None)
            .width,
    )
}

/// The one text style for every key hint and key cap: the mockup's inline 10 px, a 12 px line
/// box that keeps the row's height, and `--ink-3` from the caller.
pub(crate) fn key_hint_style(d: Div) -> Div {
    d.font(key_hint_font())
        .text_size(px(10.))
        .line_height(px(12.))
        .whitespace_nowrap()
}

fn is_key_char(ch: char) -> bool {
    matches!(
        ch,
        '⌘' | '⌥' | '⌃' | '⇧' | '↵' | '↩' | '←' | '↑' | '→' | '↓'
    )
}

/// Prose whose key sequences keep the hint face without making the sentence mono.
pub(crate) fn key_hint_prose(text: SharedString, base: &TextStyle) -> StyledText {
    let string = text.to_string();
    let mut runs = Vec::new();
    let mut start = 0;
    let mut in_keys = false;
    for (i, ch) in string.char_indices() {
        let key = is_key_char(ch) || (ch == '/' && in_keys);
        if key != in_keys {
            if i > start {
                let run = if in_keys {
                    key_style(base)
                } else {
                    base.clone()
                };
                runs.push(run.to_run(i - start));
            }
            start = i;
            in_keys = key;
        }
    }
    if string.len() > start {
        let run = if in_keys {
            key_style(base)
        } else {
            base.clone()
        };
        runs.push(run.to_run(string.len() - start));
    }
    StyledText::new(text).with_runs(runs)
}

fn key_style(base: &TextStyle) -> TextStyle {
    let font = key_hint_font();
    let mut style = base.clone();
    style.font_family = font.family;
    style.font_weight = font.weight;
    style.font_fallbacks = font.fallbacks;
    style.font_size = AbsoluteLength::Pixels(px(10.));
    style
}

/// A badge (h-5, a pill, px-2, gap-1, text-xs): an option's colour (`chip::colors`, ours), or one
/// of shadcn's variants: `secondary` (`Badge::new`), `primary`, `outline` (a `border` edge),
/// `destructive` (`destructive/10`, `/20` in the dark).
#[derive(IntoElement)]
pub struct Badge {
    base: Div,
    text: SharedString,
    colors: (Hsla, Hsla),
    outline: bool,
    close: bool,
}
impl Styled for Badge {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}
impl Badge {
    /// A grey badge.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Badge {
            base: div(),
            text: text.into(),
            colors: (color::secondary(), color::secondary_foreground()),
            outline: false,
            close: false,
        }
    }
    pub fn primary(text: impl Into<SharedString>) -> Self {
        Self::colored(text, (color::primary(), color::primary_foreground()))
    }
    pub fn outline(text: impl Into<SharedString>) -> Self {
        Badge {
            outline: true,
            ..Self::colored(text, (gpui::transparent_black(), color::foreground()))
        }
    }
    pub fn destructive(text: impl Into<SharedString>) -> Self {
        Self::colored(text, (color::destructive_soft(), color::destructive()))
    }
    /// A badge in (fill, text).
    pub fn colored(text: impl Into<SharedString>, colors: (Hsla, Hsla)) -> Self {
        Badge {
            colors,
            ..Self::new(text)
        }
    }
    /// The `i`th option colour (0–8; 9 the grey one).
    pub fn chip(text: impl Into<SharedString>, i: usize) -> Self {
        Self::colored(
            text,
            if i < 9 {
                chip::colors(i)
            } else {
                chip::neutral()
            },
        )
    }
    /// A ✕ at the end (a filter chip: `data-icon=inline-end`, pr-1.5, the glyph 12 in the text's colour).
    pub fn closable(mut self) -> Self {
        self.close = true;
        self
    }
}
impl RenderOnce for Badge {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let (bg, fg) = self.colors;
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d
            .flex_none()
            .min_h(px(g.badge_h))
            .max_w(px(180.))
            .px(px(g.badge_px))
            .rounded(px(g.badge_r))
            .bg(bg)
            .border_1()
            .border_color(if self.outline {
                color::border()
            } else {
                gpui::transparent_black()
            })
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(g.text_xs))
            .text_color(fg)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(label(self.text))
            .when(self.close, |d| {
                d.pr(px(6.)).child(icon("x", 12., fg).flex_none())
            });
        d.style().refine(&caller);
        d
    }
}

/// A key cap in a shortcut hint, outlined as the mockups' `.kbd`: Geist Mono 500 at 10.5, padding 3 / 5, a 1 px
/// `--rule-2` edge, radius 4, `--ink-3` on `--paper`.
#[derive(IntoElement)]
pub struct Kbd {
    key: SharedString,
}
impl Kbd {
    pub fn new(key: impl Into<SharedString>) -> Self {
        Kbd { key: key.into() }
    }
}
impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        key_hint_style(
            div()
                .flex_none()
                .px(px(5.))
                .py(px(3.))
                .rounded(px(super::radius::XS))
                .border_1()
                .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
                .bg(color::background())
                .flex()
                .items_center()
                .justify_center()
                .text_color(color::muted_foreground()),
        )
        .child(self.key)
    }
}

/// A shortcut as key caps (`KbdGroup`: gap-1): each stroke's keys side by side, strokes apart with a
/// `muted-foreground` → between them (a chord such as ⌘K → ⌘S).
#[derive(IntoElement)]
pub struct KbdGroup {
    strokes: Vec<Vec<String>>,
}
impl KbdGroup {
    pub fn new(strokes: Vec<Vec<String>>) -> Self {
        KbdGroup { strokes }
    }
}
impl RenderOnce for KbdGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(self.strokes.into_iter().enumerate().flat_map(|(i, keys)| {
                (i > 0)
                    .then(|| {
                        div()
                            .text_size(px(g.text_xs))
                            .text_color(color::muted_foreground())
                            .child("→")
                            .into_any_element()
                    })
                    .into_iter()
                    .chain(keys.into_iter().map(|k| Kbd::new(k).into_any_element()))
            }))
    }
}
