//! Surfaces in a page (shadcn's `Card`, `Item`, `Separator`).
//!
//! ```ignore
//! Card::new("prefs").child(row).child(Separator::new()).child(row)
//! ```

use super::base::{element, icon, label, under};
use super::{color, geo, shadow};
use gpui::prelude::FluentBuilder;
use gpui::*;

/// A card in a page (`Card`: `card`, `rounded-xl`) on affectUI's frame edge (`shadow::frame`): a
/// group of settings, a tile. It doesn't float, so no drop beyond 1–2pt. Children lay out as the
/// caller says (a column by default).
#[derive(IntoElement)]
pub struct Card {
    base: Stateful<Div>,
}
element!(Card, parent);
impl Card {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Card { base: div().id(id) }
    }
}
impl RenderOnce for Card {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let d = under(self.base, |d| {
            d.bg(color::card())
                .rounded(px(g.card_r))
                .shadow(shadow::frame())
                .flex()
                .flex_col()
                .text_size(px(g.text))
                .text_color(color::foreground())
        });
        super::base::Raised(d.into_any_element())
    }
}

/// A rule in a page or a card (`Separator`: 1pt `border`), across by default; `vertical()` stands
/// it up (in a toolbar).
#[derive(IntoElement)]
pub struct Separator {
    base: Div,
    vertical: bool,
}
impl Styled for Separator {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}
impl Default for Separator {
    fn default() -> Self {
        Self::new()
    }
}
impl Separator {
    pub fn new() -> Self {
        Separator {
            base: div(),
            vertical: false,
        }
    }
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
}
impl RenderOnce for Separator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d
            .flex_none()
            .bg(color::border())
            .when(self.vertical, |d| d.w(px(1.)).h_full())
            .when(!self.vertical, |d| d.h(px(1.)).w_full());
        d.style().refine(&caller);
        d
    }
}

/// A line in a card (shadcn's `Item`, size default: px-4 py-3.5, gap-3.5; `ItemContent` gap-1 holding
/// `ItemTitle`, text-sm `leading-snug`, and `ItemDescription`, text-sm `leading-normal`
/// `muted-foreground`; `ItemActions` gap-2): the control on the right.
#[derive(IntoElement)]
pub struct Item {
    base: Div,
    title: SharedString,
    title_selector: Option<&'static str>,
    description: Option<SharedString>,
    description_key_hints: bool,
    warning: bool,
    code: Option<SharedString>,
    disabled: bool,
    stacked: bool,
    title_end: Option<AnyElement>,
    actions: Vec<AnyElement>,
}
impl Styled for Item {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}
impl ParentElement for Item {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements)
    }
}
impl Item {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Item {
            base: div(),
            title: title.into(),
            title_selector: None,
            description: None,
            description_key_hints: false,
            warning: false,
            code: None,
            disabled: false,
            stacked: false,
            title_end: None,
            actions: vec![],
        }
    }
    /// A debug selector on the title text, so render tests can compare a row's left edge with
    /// another row's (the Item's own box includes padding and would hide a padding bug).
    pub fn title_debug_selector(mut self, selector: &'static str) -> Self {
        self.title_selector = Some(selector);
        self
    }
    pub fn description(mut self, s: Option<impl Into<SharedString>>) -> Self {
        self.description = s.map(Into::into);
        self
    }

    /// The same description, with key sequences drawn in the key-hint face.
    pub fn description_with_key_hints(mut self, s: Option<impl Into<SharedString>>) -> Self {
        self.description = s.map(Into::into);
        self.description_key_hints = true;
        self
    }

    /// Something needs the person: the title is bold, after a warning sign.
    pub fn warning(mut self, on: bool) -> Self {
        self.warning = on;
        self
    }

    /// A code to read out or compare, in the fixed-width face under the description.
    pub fn code(mut self, s: Option<impl Into<SharedString>>) -> Self {
        self.code = s.map(Into::into);
        self
    }

    /// Greyed out: title and description in the disabled ink (`--ink-4`),
    /// for a row whose control cannot be used in this build (beta sync).
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }

    /// A control at the end of the title's line: a switch that must keep its place however
    /// many lines the words and the other controls take.
    pub fn title_end(mut self, control: Option<impl IntoElement>) -> Self {
        self.title_end = control.map(IntoElement::into_any_element);
        self
    }

    /// The control goes under the words and may be as wide as the row: a text box on a phone,
    /// which beside them would squeeze the words into a narrow column.
    pub fn stacked(mut self, on: bool) -> Self {
        self.stacked = on;
        self
    }
}
impl RenderOnce for Item {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let Item {
            base: mut d,
            title,
            title_selector,
            description,
            description_key_hints,
            warning,
            code,
            disabled,
            stacked,
            title_end,
            actions,
        } = self;
        // A warning row with nothing to press leaves the words the whole width.
        let bare = warning && actions.is_empty();
        let field = title.clone();
        let words = if disabled {
            color::disabled()
        } else {
            color::foreground()
        };
        let desc_words = if disabled {
            color::disabled()
        } else {
            color::muted_foreground()
        };
        let title_row = div()
            .text_size(px(g.text))
            .line_height(px(g.text * 1.375))
            .text_color(words);
        // wraps between words: a long title at a large text size stays on the screen
        let title = label(title).wrap();
        let title_row = if warning {
            title_row
                .flex()
                .items_center()
                .gap(px(8.))
                .font_weight(FontWeight::BOLD)
                .child(icon("triangle-alert", 14., words))
                .child(div().min_w_0().child(title))
        } else {
            title_row.child(title)
        };
        let title_row = match title_end {
            Some(control) => title_row
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_none().ml_auto().child(control)),
            None => title_row,
        };
        let title_row = match title_selector {
            Some(selector) => title_row.debug_selector(move || selector.into()),
            None => title_row,
        };
        let description = description.map(|s| {
            let mut style = window.text_style();
            style.color = desc_words;
            let text = if description_key_hints {
                crate::design::badge::key_hint_prose(s, &style).into_any_element()
            } else {
                crate::ui::ui_para(s).into_any_element()
            };
            div()
                .debug_selector(|| "settings-row-desc".into())
                .text_size(px(g.text))
                .line_height(px(g.text * 1.5))
                .text_color(desc_words)
                .child(text)
        });
        let caller = std::mem::take(d.style());
        let mut d = d
            .a11y_field(field)
            .w_full()
            .px(px(g.item_px))
            .py(px(g.item_py))
            .flex()
            .items_center()
            // a warning's words run long: its controls stay by the title (mock-up `.row.stop`)
            .when(warning, |d| d.items_start())
            .justify_between()
            .gap(px(14.))
            .child(
                div()
                    .flex_1()
                    // a row that may wrap (Settings on a phone) moves its control under the text
                    // before it squeezes the words ("docume / nt"); the room is the same number of
                    // letters at any text size, so it grows with the phone's text size
                    .min_w(px(140. * crate::themes::system_text_scale()))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(title_row)
                    .when_some(description, |d, s| d.child(s))
                    .when_some(code, |d, code| {
                        d.child(
                            div()
                                .debug_selector(|| "settings-row-code".into())
                                .font_family(crate::theme::MONO_FONT)
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(desc_words)
                                .child(code),
                        )
                    }),
            )
            .when(!bare, |d| {
                d.child(
                    div()
                        .flex_none()
                        // a control that is wider than the row (a button and a switch at a
                        // large text size) puts its parts on lines of their own, never off the
                        // screen
                        .max_w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .when(stacked, |d| {
                            d.w_full().flex_col().flex_nowrap().items_stretch()
                        })
                        .children(actions),
                )
            })
            .when(stacked, |d| d.flex_wrap());
        d.style().refine(&caller);
        d
    }
}
