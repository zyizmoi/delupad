//! The Graph screen (spec 6.4 to 6.11, mockup frames 5 to 11): top bar, relation chips, the canvas, the side panel and the
//! status strip. The canvas draws only while something is changing (a drag, a settle, a path being
//! drawn): no idle animation loop and no recurring timer (CONSTITUTION articles 2 and 4).

use crate::window_frame::RoundWindow as _;
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::atoms::{btn, btn_primary, c, icon_btn, kbd, kbd_s, kg_plum, mono, num, sample};
use super::canvas::{Cells, GraphCanvas, Input, Out, Sink};
use super::last_line::EndLine;
use super::note_cards::in_filter;
use super::scene::{ALL_ON, Camera, Filter, ONLY_TENSIONS, hidden_words};
use super::{Mode, PathState, ZoomLanded};
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::focus::{RING_REACH, Roving, focusable, follow};
use crate::design::icon;
use crate::ui::{TipExt, TitleBarExt};

/// The scope button's widest (a long folder or tag name is cut there) and narrowest ("…" and the
/// arrow).
const SCOPE_MAX_W: f32 = 280.;
const SCOPE_MIN_W: f32 = 56.;

impl Workspace {
    /// How many relations of one filter the scene holds, all of them (before the
    /// chip mask): the chip's count is a count, like the Tensions
    /// chips beside the row (item 1; the 1-8 keys still work, unlabelled).
    fn gx_filter_count(&self, f: Filter) -> usize {
        // Round 5: counted once when the scene was built; a chip lookup is O(1).
        self.gx
            .scene
            .as_ref()
            .map_or(0, |s| s.filter_counts[f as usize])
    }

    /// The chips the Graph offers: every line type, but Tags only once it counts something.
    fn gx_chips(&self) -> Vec<Filter> {
        Filter::ALL
            .into_iter()
            .filter(|f| *f != Filter::Tags || self.gx_filter_count(*f) > 0)
            .collect()
    }

    fn gx_chip_button(
        &self,
        f: Filter,
        count: Option<usize>,
        available: bool,
        cx: &mut Context<Self>,
    ) -> crate::design::focus::Focusable {
        let on = self.gx.mask & f.bit() != 0;
        let (bg, fg) = if !available {
            (c(Token::Paper), c(Token::Ink3))
        } else if on {
            (c(Token::Paper3), c(Token::Ink))
        } else {
            (c(Token::Paper), c(Token::Ink3))
        };
        let border = if !available {
            c(Token::Rule)
        } else if on {
            gpui::transparent_black()
        } else {
            c(Token::Rule2)
        };
        let n = Filter::ALL
            .iter()
            .position(|x| *x == f)
            .map_or(0, |i| i + 1);
        let h = super::page::chip_h(self.gx_touch());
        let chip = div()
            .id(SharedString::from(format!("fc-{n}")))
            .h(px(h))
            .debug_selector(|| format!("gx-chip-{n}"))
            .pl(px(7.))
            .pr(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(px(12.))
            .font_weight(FontWeight(550.))
            .whitespace_nowrap()
            .when(available, |d| d.cursor_pointer())
            .child(
                div()
                    .opacity(if on && available { 1. } else { 0.55 })
                    .child(sample(f, 28., bg)),
            )
            .child(f.chip())
            .when_some(count, |d, n| {
                d.child(
                    div()
                        .flex_none()
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(n.to_string()),
                )
            })
            .when(available, |d| {
                d.on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.toggle(f);
                    cx.notify();
                }))
            });
        focusable(chip, h / 2.).disabled(!available)
    }

    pub(super) fn gx_top_bar(
        &self,
        tens: usize,
        find_on: bool,
        pane_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // the compact bar says where Tensions is, as it is drawn
        let was_in_menu = self.gx.more.tensions.take().is_some();
        // The wide form is used only when every part drawn in it fits the pane
        // (measured below, from the parts list itself -- F8; a fixed minimum
        // kept being forgotten whenever a part was added). A narrower pane (a
        // docked sidebar, or a tablet) gets the compact set below. Density
        // still comes from the pointer, not this measurement.
        let wide_candidate =
            crate::delu_mobile::metrics::current().docked() && !crate::delu_mobile::touch_targets();
        // The New note pen at the right (design-notes §11.3): a crowded bar, so
        // the pen alone -- only with no sidebar beside the page, as everywhere.
        let show_pen = self.layout_seen != crate::delu_mobile::Layout::Compact
            && !crate::delu_mobile::sidebar_beside(self.layout_seen, self.sidebar_open);
        let mode = self.gx.mode;
        // Cut to the open note, the chip says how many there are in all, as the page does.
        let tens_text = match self.gx_scope() {
            Some(scope) if mode == Mode::Tensions => {
                let shown = self.gx_tensions_of(Some(&scope), cx).len();
                if shown == tens {
                    tens.to_string()
                } else {
                    format!("{shown} of {tens}")
                }
            }
            _ => tens.to_string(),
        };
        let tchip = |id: &'static str,
                     label: &str,
                     count: String,
                     on: bool,
                     m: Mode,
                     cx: &mut Context<Self>| {
            let chip = div()
                .id(id)
                .no_drag()
                .debug_selector(|| format!("gx-pill-{id}"))
                .h(px(28.))
                .pl(px(6.))
                .pr(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(if on { c(Token::Rule3) } else { c(Token::Rule2) })
                .bg(if on {
                    c(Token::Paper3)
                } else {
                    c(Token::Raised)
                })
                .font_weight(FontWeight(600.))
                .text_size(px(12.5))
                .cursor_pointer()
                .child(kg_plum(20.))
                .child(label.to_owned())
                .child(num(count))
                .on_click(cx.listener(move |w, _, _, cx| {
                    let to = if w.gx.mode == m { Mode::Graph } else { m };
                    w.gx.card = 0;
                    w.gx_set_mode(to, cx);
                }));
            focusable(chip, 6.)
        };
        let scope_open = self.gx.scope.open;
        let scope_rec = self.gx.scope.bounds.clone();
        // Built per form (wide parts / compact bar): the same element, drawn once either way.
        let make_scope = |cx: &mut Context<Self>| {
            let scope_rec = scope_rec.clone();
            let button = div()
                .id("gx-scope")
                .when(cfg!(test), |d| d.debug_selector(|| "gx-scope".into()))
                .relative()
                .cursor_pointer()
                .when(scope_open, |d| d.bg(c(Token::Paper3)))
                .hover(|s| s.bg(c(Token::Paper3)))
                .no_drag()
                .h(px(28.))
                .px(px(10.))
                .flex()
                // gives way where the bar is short: the name is cut with "…", never below
                // room for that and the arrow
                .min_w(px(SCOPE_MIN_W))
                .max_w(px(SCOPE_MAX_W))
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .text_size(px(12.5))
                .font_weight(FontWeight(600.))
                .child(
                    div()
                        .debug_selector(|| "gx-scope-label".into())
                        .min_w_0()
                        .truncate()
                        .child(self.gx.scope.scope.label()),
                )
                .child(
                    div()
                        .debug_selector(|| "gx-scope-chevron".into())
                        .flex_none()
                        .child(icon("dl-chev-d", 16., c(Token::Ink3))),
                )
                .child(
                    canvas(move |b, _, _| scope_rec.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                // a second press closes it (the outside-press dismissal leaves this button alone)
                .on_click(cx.listener(|w, _, _, cx| {
                    w.gx.scope.open = !w.gx.scope.open;
                    cx.notify();
                }));
            focusable(button, 6.)
        };
        // the first segment goes back to the graph, as Esc does
        let table = mode == Mode::Table;
        let layout_class = crate::delu_mobile::metrics::current();
        // The wide bar's parts, built once: each entry carries the width its
        // element actually takes (measured from the same strings and metrics
        // the element is drawn with), so the sum below -- the wide/compact
        // switch -- can never forget a part (F8: three fixed-minimum bugs).
        let touch = crate::delu_mobile::touch_targets();
        // `icon_only`: the Table segment without its word, named by its tooltip instead
        let make_layout = |icon_only: bool, cx: &mut Context<Self>| {
            let segment = |id: &'static str, on: bool| {
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .no_drag()
                    .h(px(if touch { 30. } else { 22. }))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .when(on, |d| d.bg(c(Token::Raised)).font_weight(FontWeight(650.)))
                    .when(!on, |d| {
                        d.font_weight(FontWeight(550.)).text_color(c(Token::Ink2))
                    })
            };
            let links = focusable(segment("lay-links", !table).child("Links"), 4.)
                .picked(!table)
                .on_click(cx.listener(|w, _, _, cx| w.gx_set_mode(Mode::Graph, cx)));
            let words = segment("lay-table", table)
                .child(icon("dl-table", 14., c(Token::Ink2)))
                .map(|d| {
                    if icon_only {
                        d.role(gpui::Role::Button)
                            .aria_label("Table")
                            .tip("Table", None)
                    } else {
                        d.child("Table")
                    }
                });
            let words = focusable(words, 4.)
                .picked(table)
                .on_click(cx.listener(|w, _, _, cx| w.gx_set_mode(Mode::Table, cx)));
            Roving::new(
                "gx-layout",
                div()
                    .debug_selector(|| "gx-layout".into())
                    .no_drag()
                    .flex()
                    .flex_none()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Paper2))
                    .child(links)
                    .child(words),
            )
            .picks()
        };
        let find_field = self.gx.find_field.clone();
        // `fill`: as wide as the room it is given (the narrow bar's search), else the wide
        // bar's own 220
        let make_find = |fill: bool, cx: &mut Context<Self>| {
            let find = div()
                .id("gx-find")
                .debug_selector(|| "gx-find".into())
                .no_drag()
                .map(|d| {
                    if fill {
                        d.flex_1().min_w_0()
                    } else {
                        d.w(px(220.)).flex_none()
                    }
                })
                .h(px(28.))
                .pl(px(8.))
                .pr(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(c(if find_on { Token::Focus } else { Token::Rule3 }))
                .bg(c(Token::Paper))
                .text_size(px(12.5))
                .text_color(c(Token::Ink3))
                .child(icon("dl-search", 16., c(Token::Ink3)));
            match &find_field {
                Some(f) => {
                    // a press anywhere on the pill puts the caret in the field
                    let h = gpui::Focusable::focus_handle(f.read(cx), cx);
                    find.cursor_text()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&h, cx))
                        .child(div().flex_1().min_w_0().overflow_hidden().child(f.clone()))
                }
                None => find.child("Find a note"),
            }
            .when(!find_on, |d| d.child(div().ml_auto().child(kbd("/"))))
        };
        let back = |cx: &mut Context<Self>| {
            let word = div()
                .id("gx-crumb-graph")
                .debug_selector(|| "gx-crumb-graph".into())
                .no_drag()
                .px(px(4.))
                .mx(px(-4.))
                .rounded(px(4.))
                .text_color(c(Token::Ink3))
                .cursor_pointer()
                .hover(|s| s.bg(c(Token::Paper3)).text_color(c(Token::Ink)))
                .child("Graph")
                .on_click(cx.listener(|w, _, _, cx| w.gx_set_mode(Mode::Graph, cx)));
            focusable(word, 4.)
        };
        let text_w =
            |s: &str, size: f32, w: FontWeight| crate::delu_shell::bar_text_w(window, s, size, w);
        let (crumb_w, crumb) = match mode {
            Mode::Graph | Mode::Table => (
                text_w("Graph", 13., FontWeight(650.)),
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight(650.))
                    .child("Graph")
                    .into_any_element(),
            ),
            Mode::Tensions => {
                let label = "Tensions";
                // back's px(4) padding and mx(-4) margin cancel; its text is 13 regular.
                let w = text_w("Graph", 13., FontWeight(400.))
                    + 8.
                    + 16.
                    + 8.
                    + text_w(label, 13., FontWeight(650.));
                (
                    w,
                    div()
                        .flex()
                        .gap(px(8.))
                        .items_center()
                        .text_size(px(13.))
                        .child(back(cx))
                        .child(icon("dl-chev-r", 16., c(Token::Ink3)))
                        .child(div().font_weight(FontWeight(650.)).child(label))
                        .into_any_element(),
                )
            }
        };
        let toggle = crate::shell::chrome::bar_owns_toggle()
            .then_some(crate::shell::chrome::Toggle::Library);
        let (_, group_dx) = crate::shell::chrome::bar_move(toggle.is_some());
        let leading = crate::shell::chrome::leading(self, toggle, true, true, group_dx, cx);
        // Part widths, from the parts above: the switch tampers with none of them.
        let num_w = |s: &str| {
            // `num` draws mono 11.5 (advance 0.6em); the max keeps the sum honest.
            text_w(s, 11.5, FontWeight::MEDIUM)
                .max(s.chars().count() as f32 * 6.9 * crate::themes::system_text_scale())
        };
        let tchip_w = |label: &str, count: &str| {
            2. + 6. + 10. + 20. + 6. + text_w(label, 12.5, FontWeight(600.)) + 6. + num_w(count)
        };
        let seg_w = |t: &str| 18. + text_w(t, 12., FontWeight(650.));
        let layout_w =
            2. + 4. + seg_w("Links") + 2. + 18. + 14. + 5. + text_w("Table", 12., FontWeight(650.));
        let scope_label = self.gx.scope.scope.label();
        let scope_w =
            (2. + 20. + text_w(&scope_label, 12.5, FontWeight(600.)) + 6. + 16.).min(SCOPE_MAX_W);
        let mut parts: Vec<(f32, AnyElement)> = Vec::new();
        if wide_candidate {
            parts.push((
                crate::shell::chrome::leading_w(toggle.is_some(), true),
                crate::shell::chrome::by(group_dx, leading).into_any_element(),
            ));
            parts.push((
                crumb_w,
                crate::shell::chrome::by(group_dx, crumb).into_any_element(),
            ));
            if !self.gx_touch_phone() {
                parts.push((scope_w, make_scope(cx).into_any_element()));
            }
            parts.push((220., make_find(false, cx).into_any_element()));
            parts.push((layout_w, make_layout(false, cx).into_any_element()));
            parts.push((0., div().flex_1().into_any_element()));
            parts.push((
                tchip_w("Tensions", &tens_text),
                tchip(
                    "tb-tens",
                    "Tensions",
                    tens_text.clone(),
                    mode == Mode::Tensions,
                    Mode::Tensions,
                    cx,
                )
                .into_any_element(),
            ));
            if show_pen {
                parts.push((28., self.new_note_compact("tb-new-note", 28., cx)));
            }
            parts.push((28., self.gx_more_button(28., cx)));
            parts.push((6., div().w(px(6.)).flex_none().into_any_element()));
            parts.push((
                crate::shell::chrome::target(),
                self.surface_close("graph-close", cx),
            ));
        }
        let wide_needed = f32::from(crate::shell::chrome::lead())
            + f32::from(crate::shell::chrome::bar_pr())
            + parts.iter().map(|(w, _)| *w).sum::<f32>()
            + 10. * parts.len().saturating_sub(1) as f32;
        let wide_bar = wide_candidate && pane_w >= wide_needed;
        if !wide_bar {
            let phone = layout_class.phone();
            // The bar carries the toggle while a docked sidebar's room moves, at the lights'
            // inset, and glides its pair and title by the bar's own delta, never into the lights
            // (`chrome::bar_move`).
            let toggle = crate::shell::chrome::bar_owns_toggle()
                .then_some(crate::shell::chrome::Toggle::Library);
            let (_, group_dx) = crate::shell::chrome::bar_move(toggle.is_some());
            // a phone has no search here, and its view switch is in the filter sheet
            let searching = !phone && find_on;
            // a phone's bar gives the view's name the air before it, so the name stays whole
            let title_gap = !(phone && mode == Mode::Tensions);
            let leading =
                crate::shell::chrome::leading(self, toggle, !phone, title_gap, group_dx, cx);
            // What the bar needs with every part at its own width. Where the pane has less,
            // Table is its icon alone and Tensions is a row of the three-dot menu
            // (DESIGN.md §11, Chrome), so nothing is squeezed or pushed off the window.
            let tight = !phone && {
                let size = if touch { 14.5 } else { 13. };
                let title_w = match mode {
                    Mode::Graph | Mode::Table => text_w("Graph", size, FontWeight(600.)),
                    Mode::Tensions => {
                        text_w("Graph", size, FontWeight(400.))
                            + 8.
                            + 16.
                            + 8.
                            + text_w("Tensions", size, FontWeight(600.))
                    }
                };
                let mut widths = vec![
                    crate::shell::chrome::leading_w(toggle.is_some(), true),
                    title_w,
                    scope_w,
                    if touch { 44. } else { 28. }, // Find
                    layout_w,
                    tchip_w("Tensions", &tens_text),
                    28., // the three dots
                    crate::shell::chrome::target(),
                ];
                widths.extend(show_pen.then_some(28.));
                let needed = f32::from(crate::shell::chrome::lead())
                    + f32::from(crate::shell::chrome::bar_pr())
                    + widths.iter().sum::<f32>()
                    + f32::from(crate::shell::chrome::gap()) * (widths.len() - 1) as f32;
                pane_w < needed
            };
            if tight {
                self.gx.more.tensions.set(Some(tens_text.clone()));
            }
            let back_w = (!phone && mode == Mode::Tensions).then(|| {
                let size = if touch { 14.5 } else { 13. };
                text_w("Graph", size, FontWeight::NORMAL)
            });
            // the menu is built before the bar: one that is open hears of the change
            if tight != was_in_menu && self.gx.more.open {
                cx.defer_in(window, |_, _, cx| cx.notify());
            }
            // the phone's view switch lives in its filter sheet, so its bar keeps the title
            // and its empty strip drags the window (owner's chrome rule); a tablet keeps the tabs
            let tabs = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(!phone && !tight, |d| {
                    d.child(tchip(
                        "tb-tens",
                        "Tensions",
                        tens_text.clone(),
                        mode == Mode::Tensions,
                        Mode::Tensions,
                        cx,
                    ))
                });
            return div()
                .id("gx-top")
                .debug_selector(|| "gx-top".into())
                .w_full()
                .h(px(crate::shell::chrome::bar_h()))
                .flex_none()
                .flex()
                .items_center()
                .gap(crate::shell::chrome::gap())
                .pl(crate::shell::chrome::lead())
                .pr(crate::shell::chrome::bar_pr())
                .border_b_1()
                .border_color(c(Token::Rule))
                .title_bar()
                .child(crate::shell::chrome::by(group_dx, leading))
                .map(|d| {
                    if searching {
                        // the search takes the name's and the scope's room while it is typed in
                        return d.child(make_find(true, cx));
                    }
                    d.child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            // "Graph" is the way back from Tensions: the scope gives way first
                            .when_some(back_w, |d, w| d.min_w(px(w)))
                            .child(crate::shell::chrome::by(
                                group_dx,
                                crumb_touch(mode, phone, cx),
                            )),
                    )
                    // the tablet keeps the scope in the top bar too (B8, QA 49 B10); the phone's
                    // is in its filter sheet (design/mockup-ideas.html, frame phone-graph-filters)
                    .when(!phone, |d| d.child(make_scope(cx)))
                })
                // a phone's three buttons stand together, as the design's two do, so the view's
                // name keeps the gaps between them
                .map(|d| {
                    if phone {
                        // the relation chips live in a sheet on the phone (spec 6.13)
                        let filters = icon_btn("gx-filters", "dl-filter")
                            .debug_selector(|| "gx-filters".into())
                            .aria_label("Filters")
                            .size(px(44.))
                            .when(self.gx.filters, |d| d.bg(c(Token::Paper3)))
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.filters = !w.gx.filters;
                                cx.notify();
                            }));
                        return d.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .child(focusable(filters, 6.))
                                .child(self.gx_more_button(44., cx))
                                .child(crate::shell::chrome::close(self, "graph-close", cx)),
                        );
                    }
                    // both halves of the switch, so the bar says which view is on
                    d.when(!searching, |d| {
                        let find = icon_btn("gx-find-btn", "dl-search")
                            .debug_selector(|| "gx-find-btn".into())
                            .aria_label("Find a note")
                            .flex_none()
                            .size(px(if touch { 44. } else { 28. }))
                            .on_click(cx.listener(|w, _, window, cx| {
                                w.gx_find_ensure(window, cx);
                                w.gx_focus_find(window, cx);
                                cx.notify();
                            }));
                        d.child(focusable(find, 6.))
                    })
                    .child(make_layout(tight, cx))
                    // an empty box would still take a gap
                    .when(!tight, |d| d.child(tabs))
                    .children(show_pen.then(|| self.new_note_compact("tb-new-note", 28., cx)))
                    .child(self.gx_more_button(28., cx))
                    .child(crate::shell::chrome::close(
                        self,
                        "graph-close",
                        cx,
                    ))
                });
        }
        if was_in_menu && self.gx.more.open {
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
        div()
            .id("gx-top")
            .debug_selector(|| "gx-top".into())
            .w_full()
            .h(px(crate::shell::chrome::bar_h()))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(crate::shell::chrome::lead())
            .pr(crate::shell::chrome::bar_pr())
            .border_b_1()
            .border_color(c(Token::Rule))
            .title_bar()
            .children(parts.into_iter().map(|(_, el)| el))
    }

    pub(super) fn gx_filter_row(
        &self,
        ready: bool,
        pane_w: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let only = self.gx.only_tensions();
        let touch = self.gx_touch();
        // Only chips that fit whole are shown; the rest wait behind "More",
        // which pages the row forward (wrapping to the first). Widths are the
        // drawn pills measured whole (padding, sample, label, count), so no
        // chip is ever half cut behind the pill or "Only tensions".
        let label_w =
            |text: &str| crate::delu_shell::bar_text_w(window, text, 12., FontWeight(550.));
        let count_w = |text: &str| {
            if ready {
                6. + crate::delu_shell::bar_text_w(window, text, 11., FontWeight::NORMAL)
            } else {
                0.
            }
        };
        let chips = self.gx_chips();
        let widths: Vec<f32> = chips
            .iter()
            .map(|f| {
                7. + 8.
                    + 2.
                    + 28.
                    + 6.
                    + label_w(f.chip())
                    + count_w(&self.gx_filter_count(*f).to_string())
            })
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + 6. * (widths.len() - 1) as f32;
        // Item 1 (follow-up): "Only tensions" carries no number. It is a filter
        // preset, not a type: the Pulls against chip beside it counts relations
        // (9 in the demo), while the top-right Tensions chip counts tension
        // pairs on the Tensions page (6) — two different numbers under one word
        // read as a bug, so the preset goes unnumbered.
        let only_w = 6. + 8. + 2. + 16. + 6. + label_w("Only tensions");
        let more_w = 10. + 7. + 2. + label_w("More") + 3. + 14.;
        let avail_all = (pane_w - 34. - only_w - 12.).max(0.);
        let all_fit = total <= avail_all;
        let from = if all_fit {
            0
        } else {
            self.gx.page.chips_from.min(chips.len() - 1)
        };
        let avail = if all_fit {
            avail_all
        } else {
            (avail_all - more_w - 6.).max(0.)
        };
        let mut take = 0usize;
        let mut used = 0f32;
        for w in &widths[from..] {
            let need = if take == 0 { *w } else { *w + 6. };
            if take > 0 && used + need > avail {
                break;
            }
            used += need;
            take += 1;
        }
        let next_from = if from + take >= chips.len() {
            0
        } else {
            from + take
        };
        let visible: Vec<Filter> = chips[from..from + take].to_vec();
        div()
            .w_full()
            .h(px(super::page::chips_h(touch)))
            .debug_selector(|| "gx-chips-row".into())
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(20.))
            .pr(px(14.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .whitespace_nowrap()
            .overflow_hidden()
            .children(visible.into_iter().map(|f| {
                self.gx_chip_button(f, ready.then(|| self.gx_filter_count(f)), ready, cx)
                    .into_any_element()
            }))
            .when(!all_fit, |d| {
                let more = div()
                    .id("gx-chip-more")
                    .debug_selector(|| "gx-chip-more".into())
                    .h(px(super::page::chip_h(touch)))
                    .pl(px(10.))
                    .pr(px(7.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(3.))
                    .rounded_full()
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Paper))
                    .text_size(px(12.))
                    .font_weight(FontWeight(550.))
                    .text_color(c(Token::Ink3))
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .child("More")
                    .child(icon("dl-chev-r", 14., c(Token::Ink3)))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.gx.page.chips_from = next_from;
                        cx.notify();
                    }));
                d.child(focusable(more, super::page::chip_h(touch) / 2.))
            })
            .child(focusable(
                div()
                    .id("fc-only")
                    .debug_selector(|| "gx-chip-only".into())
                    .ml(px(6.))
                    .h(px(super::page::chip_h(touch)))
                    .pl(px(6.))
                    .pr(px(8.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .rounded_full()
                    .border_1()
                    .border_color(if only {
                        gpui::transparent_black()
                    } else {
                        c(Token::Rule2)
                    })
                    .bg(if only {
                        c(Token::Paper3)
                    } else {
                        c(Token::Paper)
                    })
                    .text_size(px(12.))
                    .font_weight(FontWeight(550.))
                    .cursor_pointer()
                    .text_color(if only { c(Token::Ink) } else { c(Token::Ink3) })
                    .child(kg_plum(16.))
                    .child("Only tensions")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.gx.mask = if w.gx.only_tensions() {
                            ALL_ON
                        } else {
                            ONLY_TENSIONS
                        };
                        cx.notify();
                    })),
                super::page::chip_h(touch) / 2.,
            ))
    }

    pub(crate) fn gx_touch_phone(&self) -> bool {
        crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
    }

    /// One Scope row of the phone's filter sheet: a radio dot, the label, its
    /// count. `disabled` is "Near this note" with no note open.
    #[allow(clippy::too_many_arguments)]
    fn gx_scope_row(
        &self,
        id: impl Into<gpui::ElementId>,
        probe: &'static str,
        label: String,
        count: usize,
        on: bool,
        disabled: bool,
        scope: super::scope::Scope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = div()
            .id(id)
            .when(cfg!(test) && !probe.is_empty(), |d| {
                d.debug_selector(move || probe.into())
            })
            .h(px(48.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .when(disabled, |d| d.opacity(0.5))
            .when(!disabled, |d| {
                d.cursor_pointer().on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.scope.scope = scope.clone();
                    w.gx.sheet_scope = None;
                    cx.notify();
                }))
            })
            .child(
                div()
                    .flex_none()
                    .size(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(if on {
                        c(Token::HlEdge)
                    } else {
                        c(Token::Rule2)
                    })
                    .when(on, |d| d.bg(c(Token::Hl))),
            )
            .child(div().flex_1().text_size(px(14.)).child(label))
            .child(
                div()
                    .font_family(mono())
                    .text_size(px(12.))
                    .text_color(c(Token::Ink3))
                    .child(count.to_string()),
            );
        focusable(row, 8.).disabled(disabled).into_any_element()
    }

    /// "A folder" / "A tag": opens its list in the sheet; a second press folds it.
    fn gx_scope_toggle(
        &self,
        id: &'static str,
        probe: &'static str,
        label: &'static str,
        count: usize,
        open: bool,
        tags: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toggle = div()
            .id(id)
            .when(cfg!(test) && !probe.is_empty(), |d| {
                d.debug_selector(move || probe.into())
            })
            .h(px(48.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .on_click(cx.listener(move |w, _, _, cx| {
                w.gx.sheet_scope = if open { None } else { Some(tags) };
                cx.notify();
            }))
            .child(
                div()
                    .flex_none()
                    .size(px(10.))
                    .rounded_full()
                    .border_1()
                    .border_color(if open {
                        c(Token::Ink3)
                    } else {
                        c(Token::Rule2)
                    }),
            )
            .child(div().flex_1().text_size(px(14.)).child(label))
            .child(icon(
                if open { "dl-chev-u" } else { "dl-chev-d" },
                16.,
                c(Token::Ink3),
            ))
            .child(
                div()
                    .font_family(mono())
                    .text_size(px(12.))
                    .text_color(c(Token::Ink3))
                    .child(count.to_string()),
            );
        focusable(toggle, 8.).into_any_element()
    }

    /// The sheet's Scope section: everything, one folder, one tag, the last 30 days,
    /// each with its count (design/mockup-ideas.html, frame phone-graph-filters).
    fn gx_scope_sheet(&self, cx: &mut Context<Self>) -> AnyElement {
        use super::scope::Scope;
        let scene = self.gx.scene.clone();
        let now = self.gx.scope.scope.clone();
        let all = scene.as_deref().map_or(0, |s| s.by_path.len());
        let today = super::scope::today();
        let edited = Scope::EditedWithin { days: 30 };
        let last30 = scene.as_deref().map_or(0, |s| {
            let since = today.saturating_sub(30);
            s.nodes
                .iter()
                .filter(|n| n.edited.is_some_and(|d| d >= since))
                .count()
        });
        let mut folders: std::collections::BTreeMap<&str, usize> =
            std::collections::BTreeMap::new();
        for t in scene
            .iter()
            .flat_map(|s| s.by_path.keys().filter_map(|p| p.split_once('/')))
        {
            *folders.entry(t.0).or_default() += 1;
        }
        let tags: Vec<(&str, usize)> = scene.as_deref().map_or_else(Vec::new, |s| {
            s.tag_notes
                .iter()
                .map(|(t, n)| (t.as_str(), n.len()))
                .collect()
        });
        let mut list = div().flex().flex_col().child(
            div()
                .pb(px(2.))
                .text_size(px(11.))
                .font_family(mono())
                .text_color(c(Token::Ink3))
                .child("Scope"),
        );
        list = list
            .child(self.gx_scope_row(
                "gx-scope-all-sheet",
                "sheet-scope-all",
                "All notes".to_owned(),
                all,
                now == Scope::All,
                false,
                Scope::All,
                cx,
            ))
            .child(self.gx_scope_toggle(
                "gx-scope-folder-sheet",
                "sheet-scope-folder",
                "A folder",
                folders.len(),
                self.gx.sheet_scope == Some(false),
                false,
                cx,
            ));
        if self.gx.sheet_scope == Some(false) {
            let scroll = crate::design::scroll::handle("gx-scope-folder-list");
            let mut rows = div()
                .id("gx-scope-folder-list")
                .flex()
                .flex_col()
                .max_h(px(240.))
                // the list clips: room for the rows' rings
                .mx(px(-RING_REACH))
                .px(px(RING_REACH))
                .py(px(RING_REACH))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(follow(&scroll));
            for (i, (f, n)) in folders.iter().enumerate() {
                rows = rows.child(self.gx_scope_row(
                    ("gx-scope-sheet-f", i),
                    "sheet-scope-folder-row",
                    (*f).to_owned(),
                    *n,
                    now == Scope::Folder((*f).to_owned()),
                    false,
                    Scope::Folder((*f).to_owned()),
                    cx,
                ));
            }
            list = list.child(rows);
        }
        list = list.child(self.gx_scope_toggle(
            "gx-scope-tag-sheet",
            "sheet-scope-tag",
            "A tag",
            tags.len(),
            self.gx.sheet_scope == Some(true),
            true,
            cx,
        ));
        if self.gx.sheet_scope == Some(true) {
            let scroll = crate::design::scroll::handle("gx-scope-tag-list");
            let mut rows = div()
                .id("gx-scope-tag-list")
                .flex()
                .flex_col()
                .max_h(px(240.))
                // the list clips: room for the rows' rings
                .mx(px(-RING_REACH))
                .px(px(RING_REACH))
                .py(px(RING_REACH))
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(follow(&scroll));
            for (i, (t, n)) in tags.iter().enumerate() {
                rows = rows.child(self.gx_scope_row(
                    ("gx-scope-sheet-t", i),
                    "sheet-scope-tag-row",
                    format!("#{t}"),
                    *n,
                    now == Scope::Tag((*t).to_owned()),
                    false,
                    Scope::Tag((*t).to_owned()),
                    cx,
                ));
            }
            list = list.child(rows);
        }
        list = list.child(self.gx_scope_row(
            "gx-scope-edited-sheet",
            "sheet-scope-edited",
            "Edited in the last 30 days".to_owned(),
            last30,
            now == edited,
            false,
            edited,
            cx,
        ));
        list.into_any_element()
    }

    /// The phone's filters sheet: the scope, the relation chips (each carries its
    /// line, so it is also the legend), the "Only tensions" preset, what is
    /// hidden, and Done.
    pub(crate) fn gx_filter_sheet(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        let only = self.gx.only_tensions();
        let scope_line = if self.gx.scope.scope == super::scope::Scope::All {
            None
        } else {
            self.gx_scope_line()
        };
        let summary = hidden_words(self.gx.mask).unwrap_or_else(|| "Nothing hidden".to_owned());
        let body =
            div()
                .flex()
                .flex_col()
                .px(px(16.))
                .pb(px(16.))
                .child(
                    div()
                        .h(px(48.))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight(650.))
                                .child("Filters"),
                        )
                        .child(div().flex_1())
                        .child(focusable(
                            btn("gx-filters-reset", "Reset").on_click(cx.listener(
                                |w, _, _, cx| {
                                    w.gx.mask = ALL_ON;
                                    cx.notify();
                                },
                            )),
                            6.,
                        )),
                )
                .child({
                    let tens = self.gx_counts(cx);
                    let mode = self.gx.mode;
                    let view = |id: &'static str,
                                label: String,
                                on: bool,
                                to: Mode,
                                cx: &mut Context<Self>| {
                        let pill = div()
                            .id(id)
                            .h(px(36.))
                            // Item 7 (follow-up): tighter pills so View (Links, Table,
                            // Tensions) fits one row at 390 and 360 alike.
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if on { c(Token::Rule3) } else { c(Token::Rule2) })
                            .bg(if on {
                                c(Token::Paper3)
                            } else {
                                c(Token::Raised)
                            })
                            .text_size(px(13.))
                            .font_weight(FontWeight(600.))
                            .text_color(if on { c(Token::Ink) } else { c(Token::Ink2) })
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx.filters = false;
                                w.gx_set_mode(to, cx);
                                cx.notify();
                            }));
                        focusable(pill, 8.)
                    };
                    let mut row = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .pb(px(10.))
                        .child(
                            div()
                                .font_family(mono())
                                .text_size(px(11.))
                                .text_color(c(Token::Ink3))
                                .child("View"),
                        )
                        .child(view(
                            "gx-view-graph",
                            "Links".into(),
                            mode == Mode::Graph,
                            Mode::Graph,
                            cx,
                        ))
                        .child(view(
                            "gx-view-table",
                            "Table".into(),
                            mode == Mode::Table,
                            Mode::Table,
                            cx,
                        ))
                        .child(view(
                            "gx-view-tens",
                            format!("Tensions {tens}"),
                            mode == Mode::Tensions,
                            Mode::Tensions,
                            cx,
                        ));
                    if mode == Mode::Tensions {
                        row = row.child(
                            div()
                                .w_full()
                                .debug_selector(|| "gx-tensions-view-row".into())
                                .child(self.gx_view_row(cx)),
                        );
                    }
                    row
                })
                .child(self.gx_scope_sheet(cx))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_family(mono())
                        .text_color(c(Token::Ink3))
                        .pb(px(8.))
                        .child("Show these lines"),
                )
                .child(div().flex().flex_wrap().gap(px(8.)).children(
                    self.gx_chips().into_iter().map(|f| {
                        self.gx_chip_button(f, ready.then(|| self.gx_filter_count(f)), ready, cx)
                            .into_any_element()
                    }),
                ))
                .child(
                    div().mt(px(10.)).flex().child(focusable(
                        div()
                            .id("fc-only-sheet")
                            .h(px(36.))
                            .px(px(10.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .w_auto()
                            .rounded_full()
                            .border_1()
                            .border_color(if only {
                                gpui::transparent_black()
                            } else {
                                c(Token::Rule2)
                            })
                            .bg(if only {
                                c(Token::Paper3)
                            } else {
                                c(Token::Paper)
                            })
                            .text_size(px(12.))
                            .font_weight(FontWeight(550.))
                            .text_color(if only { c(Token::Ink) } else { c(Token::Ink3) })
                            .child(kg_plum(16.))
                            .child("Only tensions")
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.mask = if w.gx.only_tensions() {
                                    ALL_ON
                                } else {
                                    ONLY_TENSIONS
                                };
                                cx.notify();
                            })),
                        18.,
                    )),
                )
                .child(
                    div()
                        .mt(px(14.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .font_family(mono())
                                .text_size(px(11.5))
                                .text_color(c(Token::Ink2))
                                .child(summary),
                        )
                        .when_some(scope_line, |d, line| {
                            d.child(
                                div()
                                    .font_family(mono())
                                    .text_size(px(11.5))
                                    .text_color(c(Token::Ink2))
                                    .child(line),
                            )
                        })
                        .child(div().flex_1())
                        .child(focusable(
                            btn_primary("gx-filters-done", "Done").on_click(cx.listener(
                                |w, _, _, cx| {
                                    w.gx.filters = false;
                                    cx.notify();
                                },
                            )),
                            6.,
                        )),
                );
        div()
            .id("gx-filters-sheet")
            .when(cfg!(test), |d| {
                d.debug_selector(|| "gx-filters-sheet".into())
            })
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            // never taller than the view it stands in: large text on a small phone scrolls it
            .max_h_full()
            .overflow_y_scroll()
            .bg(c(Token::Paper))
            .rounded_t(px(16.))
            .border_t_1()
            .border_color(c(Token::Rule2))
            .shadow(crate::design::shadow::popover())
            .occlude()
            .child(body)
            .into_any_element()
    }

    /// Medium width (portrait tablet): one pane, so the selected note's panel is a drawer.
    pub(crate) fn gx_drawer(&self) -> bool {
        crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Overlay
    }

    pub(crate) fn gx_touch(&self) -> bool {
        crate::delu_mobile::touch_targets()
    }

    /// What the canvas draws: the scene and what a frame depends on. The canvas pulls it from here when it renders
    /// (it observes the Workspace), instead of being handed it on every draw, so it can be a cached view.
    pub(crate) fn gx_input(&mut self, cx: &mut Context<Self>) -> Option<Input> {
        let scene = self.gx_scene(cx)?;
        let selected = self
            .gx
            .selected
            .as_ref()
            .and_then(|p| scene.by_path.get(p).copied());
        self.gx.revealing.set(false);
        // a path being made wins the one mark; otherwise the edge Show in graph borrowed
        let path = self.gx_path_mark(&scene, cx).or_else(|| {
            self.gx
                .focus_edge
                .as_ref()
                .and_then(|e| self.gx_edge_mark(&scene, e))
        });
        // frames only while something moves: a path being drawn (the canvas asks for its own:
        // a layout settling, a hover fading)
        // Item 20: Show in graph asked for the focused note centred; the canvas
        // keeps it centred while the layout settles and the person has not moved
        // the camera (gx_open clears the flag on the next plain open).
        let centre_selected = self.gx.fit_next;
        let animate = self.gx.revealing.get();
        let scope = self.gx.scope.set(
            &scene,
            self.reader.path.as_deref(),
            self.gx.mask,
            super::scope::today(),
        );
        let onboarding = !self.gx.onboarding_dismissed
            && !crate::settings::prefs().graph.onboarded
            && self.graph.read(cx).status().notes >= 12;
        Some(Input {
            scene,
            selected,
            centre_selected,
            depth: self.gx.depth,
            mask: self.gx.mask,
            show_all: self.gx.show_all,
            touch: self.gx_touch(),
            path,
            scope,
            animate,
            hold: self.mobile.drawer,
            onboarding,
            excerpts: crate::settings::prefs().graph.excerpts,
            idea_nodes: crate::settings::prefs().graph.idea_nodes,
            selected_idea: self.gx.idea_selected.clone(),
            root: self
                .graph
                .read(cx)
                .library()
                .map(std::path::Path::to_path_buf),
            excerpt_drops: self.graph.update(cx, |g, _| g.take_excerpt_drops()),
            page_dy: -super::page::chips_h(self.gx_touch()),
        })
    }

    /// The canvas: its own cached view ([super::canvas::GraphCanvas]) and the overlays over it, in a host that clips
    /// them. Pan, zoom and hover notify the canvas only; neither it nor the overlays are built here.
    pub(super) fn gx_canvas(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let canvas = match self.gx.canvas.clone() {
            Some(e) => e,
            None => {
                let ws = cx.entity();
                let weak = ws.downgrade();
                let sink: Sink = std::rc::Rc::new(move |out, app| {
                    if let Some(w) = weak.upgrade() {
                        w.update(app, |w, cx| w.gx_canvas_out(out, cx));
                    }
                });
                let cells = Cells {
                    cam: self.gx.cam.clone(),
                    frame: self.gx.frame.clone(),
                    origin: self.gx.origin.clone(),
                    size: self.gx.size.clone(),
                    touched: self.gx.touched.clone(),
                    shown: self.gx.shown.clone(),
                };
                let e = cx.new(|cx| {
                    let mut c = GraphCanvas::new(sink, cells);
                    c.follow(&ws, cx);
                    c
                });
                self.gx.canvas = Some(e.clone());
                e
            }
        };
        let canvas = AnyView::from(canvas)
            .cached(StyleRefinement::default().absolute().inset_0())
            .into_any_element();
        // A cached view is painted again when its element's slot is new. A scope change only dims
        // and relabels the same scene, so the canvas entity is notified (its input is read again)
        // but its cached paint could be reused: the scope is part of the host's identity, so a new
        // scope paints the canvas (QA 48 C17: the strip said "scope: Snailbox · 6 notes" while the
        // canvas kept the whole library's frame).
        let view = format!(
            "gx-host-{}-{}",
            self.gx.scope.scope.label(),
            self.reader.path.as_deref().unwrap_or_default()
        );
        div()
            .id(SharedString::from(view))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(c(Token::Paper))
            .child(canvas)
            .child(self.gx_cached_overlay(cx))
    }

    /// What the canvas reports: a line to peek at, or a click.
    pub(crate) fn gx_canvas_out(&mut self, out: Out, cx: &mut Context<Self>) {
        match out {
            // the peek card is drawn by the overlay: the Workspace and the other regions stay as they are
            // a line passing under an open menu does not take its card away
            Out::Peek(Some(_)) if self.gx.card_menu.is_some() && self.gx.peek.is_some() => {}
            Out::Peek(Some(hit)) => {
                self.gx.peek_close = None;
                if self.gx.peek != Some(hit) {
                    self.gx.peek = Some(hit);
                    if !self.gx.page.notify_overlay(cx) {
                        cx.notify();
                    }
                }
            }
            // off the line: the card waits a moment, so the pointer can reach it
            Out::Peek(None) => self.gx_peek_leave(PEEK_BRIDGE, cx),
            // the hairball guard flipped: only the strip shows it
            Out::Guard => {
                if !self.gx.page.notify_strip(cx) {
                    cx.notify();
                }
            }
            Out::Click {
                node,
                area,
                edge,
                idea,
            } => self.gx_click(node, area, edge, idea, cx),
            Out::LandCard {
                node,
                pre_cam,
                idea,
            } => {
                self.gx.pending_land = Some((
                    node,
                    pre_cam.map(|[x, y, zoom]| Camera { x, y, zoom }),
                    idea,
                ));
                cx.notify();
            }
        }
    }
    /// The (block ordinal, needle) an idea lands on: its block and the first 200
    /// chars of its plain text, for `gx_open_at_quote` (which selects it there).
    /// The note's file source (idea byte ranges are offsets in it; entry bodies
    /// are plain text and do not align), cached per note on the Graph state.
    fn idea_source_text(&mut self, rel: &str, cx: &mut Context<Self>) -> Option<String> {
        if let Some((cached_rel, text)) = &self.gx.idea_text
            && cached_rel == rel
        {
            return Some(text.clone());
        }
        let root = self.graph.read(cx).library()?;
        let text = crate::delu_graph::library::read_note(root, rel)?;
        self.gx.idea_text = Some((rel.to_owned(), text.clone()));
        Some(text)
    }

    fn gx_idea_anchor(
        &mut self,
        rel: &str,
        id: &delu_graph::IdeaId,
        cx: &mut Context<Self>,
    ) -> Option<(usize, String)> {
        let scene = self.gx.scene.as_ref()?;
        let note_ix = *scene.by_path.get(rel)?;
        let snode = scene.nodes.get(note_ix as usize)?;
        let idea = snode.ideas.iter().find(|i| &i.id == id)?;
        let range = idea.bytes.start as usize..idea.bytes.end as usize;
        let text = self.idea_source_text(rel, cx)?;
        // Plain needle from the source slice (review S7-3): the editor's block
        // text is the shown (markup-stripped) rendition, and the range must come
        // from the file source — entry bodies are plain text the ranges do not
        // align with.
        let needle: String = text
            .get(range.clone())
            .map(delu_graph::plain_text)
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        if needle.is_empty() {
            return None;
        }
        let doc = delu_md::parse(&text);
        Some((doc.block_at(range.start).unwrap_or(0), needle))
    }

    /// Slice 4 landing: the canvas reached the landing trigger on `node`.
    /// Opens the note on the normal page (the same `open` every other way
    /// uses) and remembers the zoom entry: the Graph history entry behind
    /// takes the pre-zoom camera and this note as its focus, so Back (in
    /// any of its forms) reverses the growth to exactly that camera.
    pub(crate) fn land_from_graph(
        &mut self,
        node: u32,
        pre_cam: Option<Camera>,
        idea: Option<delu_graph::IdeaId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scene) = self.gx.scene.clone() else {
            return;
        };
        let Some(n) = scene.nodes.get(node as usize) else {
            return;
        };
        let path = n.key.as_str().to_owned();
        let pre = pre_cam
            .or_else(|| {
                self.nav
                    .graph_cam()
                    .map(|rel| Camera::from_rel(rel, self.gx_bounds()))
            })
            .or_else(|| Some(scene.fit(self.gx.size.get(), 72.)));
        // The note entry behind takes the top as its restored scroll/caret:
        // the restore applies whenever the editor's load lands, which can be
        // after land_reset_editor ran (the Android landing still showed the
        // saved mid-note position). gx_open_note resolves the same id.
        if let Some(id) = self
            .entries
            .iter()
            .find(|e| e.meta.rel == path)
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|e| e.meta.rel.eq_ignore_ascii_case(&path))
            })
            .map(|e| e.id.clone())
        {
            self.nav.set_note_back_pos(&self.store.key(&id));
        }
        // Slice 7: an idea landing opens at the idea range (selected, caret at
        // its start) through the preview's quote path; the card's scroll-top
        // reset would undo it, so it is skipped on this branch.
        let landed = idea.and_then(|id| {
            self.gx.idea_selected = Some(id.clone());
            self.gx_idea_anchor(&path, &id, cx)
        });
        if let Some((ordinal, needle)) = landed {
            self.gx_open_at_quote(&path, ordinal, &needle, window, cx);
        } else {
            self.gx_open_note(&path, window, cx);
            self.land_reset_editor(window, cx);
        }
        if let Some(cam) = pre {
            let rel = cam.to_rel(self.gx_bounds());
            self.nav.set_graph_back_pos(rel, &path);
        }
        self.gx.zoom_landed = Some(ZoomLanded {
            key: path,
            pre_cam: pre,
        });
    }

    /// Slice 4 hand-off: the landed note shows the first screen the card
    /// drew (scroll and caret back at the top, not where the note was left),
    /// and on the phone the editor is not focused: zooming in is a reading
    /// gesture, so it must not raise the keyboard (a tap in the text asks
    /// for it). Desktop keeps the normal open focus, caret at the start.
    /// Note the deviation is deliberate: a plain library open on Android
    /// does focus the editor (open_focuses_editor), landing does not.
    fn land_reset_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.land_scroll_top(cx);
        if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
            self.dismiss_soft_keyboard(window, cx);
            // The open's focus lands after this frame (it was set during
            // render), so blur+dismiss again once it has: a synchronous blur
            // here races the focus it means to drop and the IME still rises.
            // The scroll reset rides the same defer: the cached editor paint
            // can reuse the pre-landing layout for the landing frame itself
            // (Android landing still showed the saved mid-note scroll), so
            // restore_top must be set again after that frame.
            cx.defer_in(window, |w, window, cx| {
                w.land_scroll_top(cx);
                if window.focused(cx).is_some() {
                    window.blur(cx);
                }
                w.dismiss_soft_keyboard(window, cx);
            });
        } else if let Some(ed) = self.editor.clone() {
            // Desktop/web landing is typable at once (the mockup's landing
            // frame shows the caret): the already-current open shortcut does
            // not refocus, so land does it here.
            let f = ed.read(cx).focus.clone();
            if !f.is_focused(window) {
                window.focus(&f, cx);
            }
        }
    }

    /// Scroll and caret to the first block's start (the hand-off's first screen).
    fn land_scroll_top(&mut self, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| {
                e.restore_top = Some((0, 0.));
                // Direct, not only restore_top: on the already-current-note
                // path the editor element is cached and its layout may not
                // re-run to consume restore_top (Android landing kept the
                // saved mid-note scroll). The scroll handle's offset is
                // paint-time state, so this moves the view either way.
                e.page.scroll_to(gpui::ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
                if let Some(first) = e.core.doc.blocks.first() {
                    let head = delu_doc::editor::core::Pos::new(first.id, 0);
                    e.core.sel = delu_doc::editor::core::Selection { anchor: head, head };
                }
                cx.notify();
            });
        }
    }
    fn gx_click(
        &mut self,
        node: Option<u32>,
        area: Option<u32>,
        edge: Option<u32>,
        idea: Option<delu_graph::IdeaId>,
        cx: &mut Context<Self>,
    ) {
        // An idea pick selects the idea (and its note); a plain note pick clears it.
        self.gx.idea_selected = idea;
        let scene = self.gx.scene.clone();
        if let (Some(n), Some(s)) = (node, &scene) {
            if let Some(found) = s.nodes.get(n as usize) {
                let path = found.key.as_str().to_owned();
                self.gx_select(Some(path), cx);
            }
        } else if let (Some(a), Some(s)) = (area, &scene) {
            if let Some(ar) = s.areas.iter().find(|x| x.id == a) {
                let zoom = (160. / (ar.r * 2.)).max(self.gx.cam.get().map_or(1., |c| c.zoom)) * 1.3;
                self.gx_move_to(
                    Camera {
                        x: ar.c[0],
                        y: ar.c[1],
                        zoom,
                    },
                    cx,
                );
            }
        } else if let Some(e) = edge {
            self.gx.peek = Some(e);
            cx.notify();
        } else {
            self.gx.peek = None;
            self.gx.selected = None;
            cx.notify();
        }
    }

    /// Moves the camera to `to` as the motion level says (motion-v2 §3.2): the canvas springs or
    /// eases it, and asks for the frames; without a canvas yet (a test) the camera is set directly.
    /// Canvas-originated calls arrive through the deferred sink (`GraphCanvas::tell`), never from
    /// inside the canvas's own update, so the `canvas.update` below cannot reenter it.
    fn gx_move_to(&mut self, to: Camera, cx: &mut Context<Self>) {
        self.gx.touched.set(true);
        match self.gx.canvas.clone() {
            Some(canvas) => canvas.update(cx, |c, cx| c.ease_to(to, cx)),
            None => self.gx.cam.set(Some(to)),
        }
        cx.notify();
    }

    /// The zoom buttons: the canvas eases the camera there (a wheel or pinch is the user's own, direct).
    pub(crate) fn gx_zoom(&mut self, f: f32, at: Option<[f32; 2]>, cx: &mut Context<Self>) {
        let Some(cam) = self.gx.cam.get() else { return };
        let size = self.gx.size.get();
        let at = at.unwrap_or([size[0] / 2., size[1] / 2.]);
        self.gx_move_to(cam.zoom_at(f, at, size), cx);
    }

    /// The Fit button: back to the whole graph, as a camera move (G5).
    pub(crate) fn gx_fit(&mut self, cx: &mut Context<Self>) {
        match self.gx.canvas.clone() {
            Some(canvas) => canvas.update(cx, |c, cx| c.fit_camera(cx)),
            None => {
                self.gx.cam.set(None);
                cx.notify();
            }
        }
    }

    /// The overlays on the canvas: zoom buttons, the loose notes pill.
    pub(super) fn gx_overlays(
        &self,
        scene: &super::scene::Scene,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // a library with no areas keeps its loose notes in a row along the bottom (expanded and wide windows);
        // otherwise they wait in the pill
        let loose = self.gx_loose_rows(scene).len();
        let as_row = scene.areas.is_empty() && !self.gx_touch() && scene.connected() > 0;
        let touch = self.gx_touch();
        let zb_size = if touch { 44. } else { 32. };
        let zb = |id: &'static str, name: &'static str, f: Option<f32>, cx: &mut Context<Self>| {
            let button = div()
                .id(id)
                .debug_selector(move || id.into())
                .size(px(zb_size))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(c(Token::Paper3)))
                .text_color(c(Token::Ink2))
                .child(icon(name, 16., c(Token::Ink2)))
                .on_click(cx.listener(move |w, _, _, cx| match f {
                    Some(f) => w.gx_zoom(f, None, cx),
                    None => {
                        w.gx_fit(cx);
                        w.gx.selected = None;
                        cx.notify();
                    }
                }));
            // the stack's corners are each end button's own: a clip on the stack would cut a ring
            match id {
                "z-in" => button.rounded_t(px(5.)),
                "z-out" if touch => button.rounded_b(px(5.)),
                "z-fit" => button.rounded_b(px(5.)),
                _ => button,
            }
        };
        // Drawn in the order they are read, which is the order Tab takes them: the loose notes at
        // the left, then Fit above the zoom stack.
        let mut v = Vec::new();
        if as_row && loose > 0 {
            v.push(self.gx_loose_row(scene, cx));
        } else if loose > 0 {
            v.push(
                focusable(
                    div()
                        .id("gx-loose-pill")
                        .debug_selector(|| "gx-loose-pill".into())
                        .absolute()
                        .left(px(20.))
                        .bottom(px(16.))
                        .occlude()
                        .h(px(28.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Raised))
                        .text_size(px(12.5))
                        .font_weight(FontWeight(600.))
                        .text_color(c(Token::Ink2))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(Token::Paper3)))
                        .on_click(cx.listener(|w, _, _, cx| w.gx_open_loose(cx)))
                        .child(super::loose::ring(9.))
                        .child("Loose notes")
                        .child(num(loose.to_string())),
                    6.,
                )
                .into_any_element(),
            );
        }
        if touch {
            // Item 3 (follow-up): on touch the labelled Fit chip above the stack is
            // the one Fit (the stack's icon Fit would duplicate it); the stack
            // keeps only + and -. A labelled way back after a pan (UI audit F11).
            v.push(
                focusable(
                    div()
                        .id("gx-fit-chip")
                        .debug_selector(|| "gx-fit-chip".into())
                        .absolute()
                        .right(px(16.))
                        .bottom(px(16. + zb_size * 2. + 11.))
                        .occlude()
                        .h(px(44.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(22.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Raised))
                        .shadow(crate::design::shadow::popover())
                        .text_size(px(13.))
                        .font_weight(FontWeight(600.))
                        .text_color(c(Token::Ink))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(Token::Paper3)))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.gx_fit(cx);
                            w.gx.selected = None;
                            cx.notify();
                        }))
                        .child(icon("dl-fit", 16., c(Token::Ink2)))
                        .child("Fit"),
                    22.,
                )
                .into_any_element(),
            );
        }
        v.push(
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                // A press on a zoom button is the button's alone: without it the canvas under the
                // overlay also takes the press, clears the picked note and refits, which hides the
                // zoom it just made (QA 57: "+ did nothing").
                .occlude()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .child(focusable(zb("z-in", "dl-plus", Some(1.3), cx), 5.))
                .child(div().h(px(1.)).bg(c(Token::Rule)))
                .child(focusable(zb("z-out", "dl-minus", Some(1. / 1.3), cx), 5.))
                .when(!touch, |d| {
                    d.child(div().h(px(1.)).bg(c(Token::Rule)))
                        .child(focusable(zb("z-fit", "dl-fit", None, cx), 5.))
                })
                .into_any_element(),
        );
        v
    }

    /// The pointer left the line or the card: the card closes after `wait`, unless the pointer is on it or on
    /// another line by then.
    fn gx_peek_leave(&mut self, wait: std::time::Duration, cx: &mut Context<Self>) {
        // the card stays while its menu is open, which hangs outside it
        if self.gx.peek.is_none() || self.gx.peek_hold || self.gx.card_menu.is_some() {
            return;
        }
        self.gx.peek_close = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |w, cx| {
                w.gx.peek_close = None;
                if w.gx.peek_hold || w.gx.peek.take().is_none() {
                    return;
                }
                if !w.gx.page.notify_overlay(cx) {
                    cx.notify();
                }
            });
        }));
    }

    /// The pointer entered or left the peek card.
    fn gx_peek_card_hover(&mut self, on: bool, cx: &mut Context<Self>) {
        self.gx.peek_hold = on;
        if on {
            self.gx.peek_close = None;
        } else {
            self.gx_peek_leave(PEEK_AFTER_CARD, cx);
        }
    }

    /// The peek card on a line (spec 6.9): the relation, the two quotes, where it comes from.
    /// A line between two notes carries their card's line, which opens the same menu as in the list.
    pub(super) fn gx_peek(
        &mut self,
        scene: &super::scene::Scene,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let e = scene.edges.get(self.gx.peek? as usize)?;
        let (a, b) = (
            scene.nodes.get(e.a as usize)?,
            scene.nodes.get(e.b as usize)?,
        );
        let card = self.gx_card_between(a.key.as_str(), b.key.as_str(), cx);
        let found = card
            .as_ref()
            .and_then(|c| c.find())
            .map(|f| f.edge().clone());
        let g = self.graph.read(cx);
        let view = found
            .and_then(|id| g.engine().and_then(|en| en.edge(&id)))
            .or_else(|| {
                e.rels
                    .iter()
                    .find_map(|r| g.engine().and_then(|en| en.edge(&r.1)))
            })?;
        let quotes: Vec<(String, String)> = view
            .quotes
            .iter()
            .map(|q| {
                (
                    if q.note == a.key {
                        a.title.clone()
                    } else {
                        b.title.clone()
                    },
                    q.exact.clone(),
                )
            })
            .collect();
        let id = view.id.clone();
        let sz = self.gx.size.get();
        let open_rel = {
            let sel = self.gx.selected.as_deref();
            let far = if sel.is_some_and(|s| a.key.as_str().eq_ignore_ascii_case(s)) {
                b
            } else {
                a
            };
            far.key.as_str().to_owned()
        };
        // Only a similar topic has its own "Not related" here; the rest is in the card's menu.
        let similar = match &card {
            Some(card) => super::note_cards::only_similar(card),
            None => matches!(view.origin, delu_graph::Origin::Computed),
        };
        let source: Vec<String> = match &card {
            Some(card) => self
                .gx_card_foot(card, cx)
                .into_iter()
                .map(|l| l.words)
                .filter(|words| !words.is_empty())
                .collect(),
            None => match view.origin {
                delu_graph::Origin::Authored => Vec::new(),
                delu_graph::Origin::Computed => vec!["Found on this device, no AI".into()],
                _ => vec!["Found by Delu".into()],
            },
        };
        let heading = match card {
            Some(card) => self.gx_card_line(&card, super::note_cards::Spot::Line, window, cx),
            None => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .font_weight(FontWeight(700.))
                .child(sample(Filter::of(view.ty), 28., c(Token::Raised)))
                .child(super::panel::capitalise(&view.label))
                .into_any_element(),
        };
        Some(
            div()
                .id("peek-card")
                .on_hover(cx.listener(|w, on, _, cx| w.gx_peek_card_hover(*on, cx)))
                .absolute()
                .left(px((sz[0] / 2. - 160.).max(8.)))
                .bottom(px(70.))
                .w(px(320.))
                .p(px(14.))
                .pt(px(14.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .shadow(crate::design::shadow::popover())
                .text_size(px(13.))
                .text_color(c(Token::Ink))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child({
                    let (one, two) = (a.title.clone(), b.title.clone());
                    let words = format!("{one} and {two}");
                    div()
                        .debug_selector(move || format!("gx-peek-names {one} / {two}"))
                        .truncate()
                        .font_weight(FontWeight(650.))
                        .child(words)
                })
                .child(heading)
                .children(
                    quotes
                        .into_iter()
                        .map(|(t, q)| super::panel::quote(&t, &q, 3).into_any_element()),
                )
                .children(source.into_iter().map(|words| {
                    div()
                        .mt(px(4.))
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(words)
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .mt(px(6.))
                        .when(similar, |d| {
                            d.child(focusable(
                                btn("pk-no", "Not related")
                                    .debug_selector(|| "pk-no".into())
                                    .h(px(26.))
                                    .px(px(8.))
                                    .text_size(px(12.))
                                    .on_click(cx.listener(move |w, _, window, cx| {
                                        w.gx_dismiss(&id, window, cx);
                                        w.gx.peek = None;
                                    })),
                                6.,
                            ))
                        })
                        .child(focusable(
                            btn("pk-open", "Open note")
                                .debug_selector(|| "pk-open".into())
                                .h(px(26.))
                                .px(px(8.))
                                .text_size(px(12.))
                                .child(kbd_s("\u{21b5}", c(Token::Ink3)))
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.gx.peek = None;
                                    w.gx_open_note(&open_rel, window, cx);
                                })),
                            6.,
                        )),
                )
                .into_any_element(),
        )
    }
    /// The selected idea's inspector section (graph-idea-nodes slice 6, mockup frame 3):
    /// its full label in serif (the writer's words, derived from the note), its path in
    /// mono, its idea-level edges, and Open at this idea. Nothing here edits the note.
    fn gx_idea_section(&mut self, me: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.gx.idea_selected.clone()?;
        let scene_rc = self.gx.scene.clone()?;
        let scene = &scene_rc;
        let note_ix = *scene.by_path.get(me)?;
        let snode = scene.nodes.get(note_ix as usize)?;
        let (idea_ix, idea) = snode.ideas.iter().enumerate().find(|(_, i)| i.id == id)?;
        let text = self.idea_source_text(me, cx)?;
        let range = idea.bytes.start as usize..idea.bytes.end as usize;
        let label = delu_graph::idea_label(&text, range.clone())?;
        let doc = delu_md::parse(&text);
        let heading = if idea.heading_block == u32::MAX {
            String::new()
        } else {
            doc.blocks()
                .get(idea.heading_block as usize)
                .map_or_else(String::new, |b| b.text.clone())
        };
        let heading = if idea.list_item && !heading.is_empty() {
            format!("{heading} \u{b7} list")
        } else {
            heading
        };
        let ordinal = doc.block_at(range.start).unwrap_or(0);
        let needle: String = text
            .get(range.clone())
            .map(delu_graph::plain_text)
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        let me_o = me.to_owned();
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pb(px(12.))
            .child(
                div()
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child("SELECTED IDEA"),
            )
            .child(
                div()
                    .font_family(crate::theme::PROSE_FONT)
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .text_color(c(Token::Ink))
                    .child(label),
            )
            .child(
                div()
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(if heading.is_empty() {
                        me.to_owned()
                    } else {
                        format!("{me} \u{203a} {heading}")
                    }),
            );
        for e in scene
            .idea_edges
            .iter()
            .filter(|e| {
                (e.a_note == note_ix && e.a_ix == idea_ix)
                    || (e.b_note == note_ix && e.b_ix == idea_ix)
            })
            .take(6)
        {
            let other = if e.a_note == note_ix && e.a_ix == idea_ix {
                e.b_note
            } else {
                e.a_note
            };
            let other_title = scene
                .nodes
                .get(other as usize)
                .map_or_else(|| "?".to_owned(), |n| n.title.clone());
            section = section.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .text_size(px(12.))
                    .child(
                        div()
                            .text_color(c(Token::Ink2))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(other_title),
                    )
                    .child(
                        div()
                            .font_family(mono())
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child(e.ty.label()),
                    ),
            );
        }
        section = section.child(
            div().mt(px(4.)).child(focusable(
                btn_primary("sp-open-idea", "Open at this idea")
                    .h(px(26.))
                    .px(px(7.))
                    .text_size(px(12.))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx_open_at_quote(&me_o, ordinal, &needle, window, cx);
                    })),
                6.,
            )),
        );
        Some(section.into_any_element())
    }

    /// The side panel of a selected note (spec 6.4): title, actions, the compass, the connections.
    pub(super) fn gx_side(
        &mut self,
        me: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side_w = self.gx_side_w(window);
        let phone_sheet =
            crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let drawer = self.gx_drawer();
        // Item 32: key caps on the sheet's buttons only where keys are shown.
        let keys_shown = crate::shortcuts::show_hints() && !phone_sheet;
        let (title, words) = self
            .entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case(me))
            .map(|e| {
                (
                    crate::settings::display_title(&e.title),
                    e.body.split_whitespace().count(),
                )
            })
            .unwrap_or_else(|| (me.to_owned(), 0));
        let depth = self.gx.depth;
        let path_on = self.gx.path.is_some();
        let me_o = me.to_owned();
        let me2 = me.to_owned();
        let idea_section = self.gx_idea_section(me, cx);
        let idea_children: Vec<AnyElement> = idea_section.into_iter().collect();
        let head = div()
            .flex_none()
            .p(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .flex()
            .flex_col()
            .children(idea_children)
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(px(17.))
                    .font_weight(FontWeight(650.))
                    .line_height(px(20.))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(5.))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(me.to_owned()),
            )
            .child(
                div()
                    .mt(px(2.))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(format!("{words} words")),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .items_center()
                    .child(focusable(
                        btn_primary("sp-open", "Open note")
                            .debug_selector(|| "sp-open".into())
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            // Item 32: no key caps on touch (the sheet's own phone form).
                            .when(keys_shown, |d| d.child(kbd_s("\u{21b5}", c(Token::Paper3))))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&me_o, window, cx)
                            })),
                        6.,
                    ))
                    .child(focusable(
                        btn("sp-focus", "Focus note")
                            .debug_selector(|| "sp-focus".into())
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            .when(keys_shown, |d| d.child(kbd_s("\u{2423}", c(Token::Ink3))))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let (Some(s), Some(sel)) =
                                    (w.gx.scene.clone(), w.gx.selected.clone())
                                    && let Some(ix) = s.by_path.get(&sel)
                                {
                                    let z = w.gx.cam.get().map_or(1.5, |c| c.zoom.max(1.5));
                                    w.gx_move_to(s.centre_on(*ix, z), cx);
                                }
                            })),
                        6.,
                    ))
                    .child(focusable(
                        btn("sp-path", "Path from here")
                            .debug_selector(|| "sp-path".into())
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            .when(keys_shown, |d| d.child(kbd_s("P", c(Token::Ink3))))
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx.path = Some(PathState {
                                    from: Some(me2.clone()),
                                    picking: true,
                                    ..Default::default()
                                });
                                cx.notify();
                            })),
                        6.,
                    )),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(c(Token::Ink3))
                    .child("Depth")
                    .child(
                        Roving::new(
                            "gx-depth",
                            div()
                                .flex()
                                .gap(px(2.))
                                .p(px(2.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(c(Token::Rule2))
                                .bg(c(Token::Paper2))
                                .children((1u8..=3).map(|d| {
                                    let step = div()
                                        .id(SharedString::from(format!("dp-{d}")))
                                        .debug_selector(move || format!("dp-{d}"))
                                        .w(px(30.))
                                        .h(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .text_size(px(12.))
                                        .cursor_pointer()
                                        .when(d == depth, |x| {
                                            x.bg(c(Token::Raised))
                                                .font_weight(FontWeight(650.))
                                                .text_color(c(Token::Ink))
                                        })
                                        .when(d != depth, |x| {
                                            x.text_color(c(Token::Ink2))
                                                .hover(|h| h.bg(c(Token::Paper3)))
                                        })
                                        .child(d.to_string());
                                    focusable(step, 4.)
                                        .picked(d == depth)
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            w.gx.depth = d;
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                })),
                        )
                        .picks(),
                    )
                    .child(kbd("["))
                    .child(kbd("]")),
            );
        let body: AnyElement = if path_on {
            self.gx_chain(cx)
        } else {
            let compass = self
                .gx_compass(me, side_w, 250., true, cx)
                .border_b_1()
                .border_color(c(Token::Rule));
            let groups = self.gx_groups(me, window, cx);
            div()
                .id("gx-side-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.gx.list_scroll)
                .child(follow(&self.gx.list_scroll))
                .flex()
                .flex_col()
                .child(compass)
                .child(self.gx_list_body(groups, cx).px(px(16.)).pr(px(12.)))
                .into_any_element()
        };
        div()
            .id("gx-side")
            .debug_selector(|| "gx-side".into())
            .flex()
            .flex_col()
            .flex_none()
            .min_h_0()
            .bg(c(Token::Paper))
            // a phone gets the selected note as a sheet over the foot of the canvas (design/mockup-ideas.html, frame phone-graph)
            .when(!phone_sheet, |d| {
                d.w(px(side_w))
                    .h_full()
                    .border_l_1()
                    .border_color(c(Token::Rule))
            })
            // medium width: a 340 px drawer from the right, over the scrim
            .when(drawer, |d| {
                d.absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .shadow(crate::design::shadow::popover())
                    .occlude()
            })
            .when(phone_sheet, |d| {
                d.absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(gpui::relative(0.46))
                    .rounded_t(px(16.))
                    .border_t_1()
                    .border_color(c(Token::Rule2))
                    .shadow(crate::design::shadow::popover())
                    .occlude()
            })
            .child(head)
            .child(body)
            .into_any_element()
    }

    /// The path as a vertical chain (spec 6.11).
    fn gx_chain(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(ps) = self.gx.path.clone() else {
            return div().into_any_element();
        };
        let (Some(from), Some(to)) = (ps.from.clone(), ps.to.clone()) else {
            return div()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .text_size(px(13.))
                .text_color(c(Token::Ink2))
                .child(
                    div()
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .child("Pick a second note"),
                )
                .child("Click a note, or search above.")
                .child(focusable(
                    btn("pp-cancel", "Cancel")
                        .debug_selector(|| "pp-cancel".into())
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.gx.path = None;
                            cx.notify();
                        })),
                    6.,
                ))
                .into_any_element();
        };
        let found = self.graph.read(cx).path_avoiding(&from, &to, &ps.avoid);
        let direct = self
            .graph
            .read(cx)
            .path(&from, &to)
            .is_some_and(|p| p.steps.len() == 1);
        let title_for = |s: &Workspace, k: &str| {
            s.entries
                .iter()
                .find(|e| e.meta.rel.eq_ignore_ascii_case(k))
                .map(|e| crate::settings::display_title(&e.title))
                .unwrap_or_else(|| k.to_owned())
        };
        let mut col = div().flex().flex_col().px(px(16.)).pt(px(14.));
        match found {
            None => {
                col = col.child(
                    div()
                        .text_size(px(13.))
                        .text_color(c(Token::Ink2))
                        .child("These notes don't connect yet."),
                );
            }
            Some(p) => {
                let dot = |cur: bool| {
                    div()
                        .size(px(12.))
                        .rounded_full()
                        .flex_none()
                        .when(cur, |d| {
                            d.bg(c(Token::Hl)).border_2().border_color(c(Token::HlEdge))
                        })
                        .when(!cur, |d| d.bg(c(Token::Ink)))
                };
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(dot(true))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight(600.))
                                .child(title_for(self, &from)),
                        ),
                );
                for (i, st) in p.steps.iter().enumerate() {
                    let t = match &st.to {
                        delu_graph::Endpoint::Note { title, .. } => title.clone(),
                        _ => String::new(),
                    };
                    let quotes: Vec<String> = st
                        .edge
                        .quotes
                        .iter()
                        .take(2)
                        .map(|q| q.exact.clone())
                        .collect();
                    col = col.child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(12.))
                                    .flex()
                                    .justify_center()
                                    .child(div().w(px(2.)).h_full().bg(c(Token::Ink))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .pt(px(10.))
                                    .pb(px(12.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight(600.))
                                            .text_color(c(Token::Ink2))
                                            .mb(px(6.))
                                            .child(st.edge.label.clone())
                                            .when(
                                                matches!(
                                                    st.edge.ty,
                                                    delu_graph::EdgeType::SimilarTo
                                                ),
                                                |d| {
                                                    d.child(num(format!("({:.2})", st.edge.weight)))
                                                },
                                            ),
                                    )
                                    .children(quotes.into_iter().map(|q| {
                                        super::panel::quote("", &q, 2).into_any_element()
                                    })),
                            ),
                    );
                    let last = i + 1 == p.steps.len();
                    col = col.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(dot(false).when(last, |d| d))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight(600.))
                                    .child(t),
                            ),
                    );
                }
            }
        }
        let note = direct.then(|| div().mt(px(12.)).text_size(px(12.5)).text_color(c(Token::Ink3)).child("They also pull against each other. That line is left out so this path shows the rest."));
        let scroll = crate::design::scroll::handle("gx-chain");
        div()
            .id("gx-chain")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(follow(&scroll))
            .flex()
            .flex_col()
            .child(col.children(note))
            .child(
                div()
                    .flex_none()
                    .p(px(16.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(c(Token::Rule))
                    .flex()
                    .gap(px(6.))
                    .child(focusable(
                        btn("pp-another", "Another route").on_click(cx.listener(|w, _, _, cx| {
                            if let Some(ps) = w.gx.path.as_mut() {
                                ps.route += 1;
                            }
                            w.gx_another_route(cx);
                        })),
                        6.,
                    ))
                    .child(focusable(
                        btn("pp-clear", "Clear path").on_click(cx.listener(|w, _, _, cx| {
                            w.gx.path = None;
                            cx.notify();
                        })),
                        6.,
                    )),
            )
            .into_any_element()
    }

    /// "Another route": the next shortest path that avoids the middle note.
    fn gx_another_route(&mut self, cx: &mut Context<Self>) {
        let Some(ps) = self.gx.path.clone() else {
            return;
        };
        let (Some(from), Some(to)) = (ps.from.clone(), ps.to.clone()) else {
            return;
        };
        let now = self.graph.read(cx).path_avoiding(&from, &to, &ps.avoid);
        if let Some(p) = now {
            let mids: Vec<String> = p
                .steps
                .iter()
                .skip(1)
                .filter_map(|s| s.from.note().map(|k| k.as_str().to_owned()))
                .collect();
            if let Some(ps) = self.gx.path.as_mut() {
                ps.avoid.extend(mids);
            }
        }
        cx.notify();
    }

    /// The status strip (28 px, mono): counts, focus, what a filter hides.
    pub(super) fn gx_status(
        &self,
        scene: Option<&super::scene::Scene>,
        pane_w: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let st = self.graph.read(cx).status();
        let mut left: Vec<String> = Vec::new();
        // where the focused note's name stands in `left`
        let mut name_at = None;
        // The hold is the one thing the strip says while it lasts: the reader is waiting for the
        // consent sheet, not counting relations.
        if self.reader.consent_held {
            left.push(crate::delu_reader::state::say::PERMISSION.to_owned());
        }
        let frame = self.gx.frame.borrow();
        let hidden = hidden_words(self.gx.mask);

        let (connected, loose) = scene.map_or((0, 0), |s| (s.connected(), s.loose.len()));
        let building = match st.phase {
            crate::delu_graph::model::Phase::Building { done, total } => Some((done, total)),
            _ => None,
        };
        if !self.reader.consent_held {
            // when loose notes outnumber the connected ones the strip counts both sides;
            // on a phone with a picked note the short focus line is the whole strip
            // (items 31 and follow-up 2: nothing picked, nothing focused to report)
            let phone_focused =
                self.gx_touch_phone() && self.gx.picked && self.gx.selected.is_some();
            if loose > connected && connected > 0 && !phone_focused {
                left.push(format!(
                    "{} connected \u{b7} {} loose",
                    fmt_n(connected),
                    fmt_n(loose)
                ));
            }
            if let Some((d, t)) = building {
                left.push(super::panel::indexing_words(d, t));
            } else {
                let total = scene.map_or(0, |s| s.edges.len());
                let shown = scene.map_or(0, |s| s.lines_visible(self.gx.mask));
                let focus = if phone_focused || !self.gx_touch_phone() {
                    self.gx.selected.as_ref().map(|sel| {
                        let title = self
                            .entries
                            .iter()
                            .find(|e| e.meta.rel.eq_ignore_ascii_case(sel))
                            .map(|e| crate::settings::display_title(&e.title))
                            .unwrap_or_else(|| sel.clone());
                        let connections = self
                            .gx_cards(sel, cx)
                            .iter()
                            .filter(|c| in_filter(c, self.gx.mask))
                            .count();
                        (title, self.gx.depth, connections)
                    })
                } else {
                    None
                };
                name_at = (focus.is_some() && !self.gx_touch_phone()).then_some(left.len());
                left.extend(status_line(&StatusLineState {
                    notes: st.notes,
                    areas: st.areas,
                    total,
                    shown,
                    focus,
                    short: self.gx_touch_phone(),
                }));
                if let Some(line) = self.gx_scope_line()
                    && !phone_focused
                {
                    left.push(line);
                }
            }
        }
        /// The strip's one line of text.
        const LINE: f32 = 16.;
        const AREA_LINKS_ONLY: &str = "Showing area links only";
        let guard = frame.as_ref().is_some_and(|f| f.guard);
        let phone = self.gx_touch_phone();
        // Whether the whole line fits, the area links' reason included. The strip's face has one
        // advance, 0.6 of its 11 px, and its items stand 16 px apart inside 34 px of padding.
        let explain = guard && {
            let words = left
                .iter()
                .map(String::as_str)
                .chain(hidden.iter().flat_map(|w| [w.as_str(), "Show all"]))
                .chain([AREA_LINKS_ONLY, "Show all links"]);
            34. + words
                .map(|w| w.chars().count() as f32 * 6.6 + 16.)
                .sum::<f32>()
                <= pane_w
        };
        // a phone's line is one run that ends in an ellipsis: what is hidden leads it
        if phone && let Some(words) = &hidden {
            left.insert(0, words.clone());
        }
        // A phone or tablet draws edge to edge: the footer's line sits above the home indicator,
        // as the note's status bar and the library's footer do (design-notes 11.10). The bar
        // itself keeps its 28 px and adds the inset below the line.
        let safe_bottom = if self.gx_touch() {
            crate::delu_mobile::insets::under_page()
        } else {
            0.
        };
        let link = |id: &'static str, words: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_none()
                .rounded(px(4.))
                .text_color(c(Token::Ink2))
                .underline()
                .cursor_pointer()
                .child(words)
        };
        let mut row = div()
            .w_full()
            .debug_selector(|| "gx-strip".into())
            .h(px(super::page::STRIP_H + safe_bottom))
            .pb(px(safe_bottom))
            .id("gx-strip")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .pl(px(20.))
            .pr(px(14.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .font_family(mono())
            .text_size(px(11.))
            .text_color(c(Token::Ink3))
            .whitespace_nowrap()
            .overflow_hidden()
            // A phone has no room for the whole line and a sideways scroll hides its end: the
            // line is one run that ends in an ellipsis, inside the strip (QA 57).
            .when(phone, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .debug_selector(|| "gx-strip-text".into())
                        .child(left.join("  ")),
                )
            })
            // Where the window is short the words are cut, never what comes after them. With a note
            // focused, its two figures stand; the scope's line goes first, then its name.
            .when(!phone && !left.is_empty(), |d| {
                let cut = |words: &[String]| {
                    (!words.is_empty()).then(|| div().min_w_0().truncate().child(words.join("   ")))
                };
                match name_at.filter(|at| at + 3 <= left.len()) {
                    Some(at) => {
                        let (before, rest) = left.split_at(at);
                        let (name, rest) = rest.split_at(1);
                        let (figures, after) = rest.split_at(2);
                        d.children(cut(before))
                            .children(cut(name))
                            .child(div().flex_none().child(figures.join("   ")))
                            .children(cut(after).map(|mut tail| {
                                tail.style().flex_shrink = Some(1000.);
                                tail
                            }))
                    }
                    None => d.children(cut(&left)),
                }
            });
        // never a modal: a failure is one plain line in the strip (spec 6.5, Error;
        // the shared plain mapping, never a provider body)
        if let Some(e) = &st.error {
            row = row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(c(Token::Ink2))
                    .child(e.display_line()),
            );
        }
        if let Some(words) = hidden {
            row = row
                .when(!phone, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .debug_selector(|| "st-hidden".into())
                            .text_color(c(Token::Ink2))
                            .child(words),
                    )
                })
                .child(focusable(
                    link("st-all", "Show all").on_click(cx.listener(|w, _, _, cx| {
                        w.gx.mask = ALL_ON;
                        cx.notify();
                    })),
                    4.,
                ));
        }
        if guard {
            row = row
                // the link says enough on its own: the reason is left out whole where it would
                // cut into the rest
                .when(!phone && explain, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .debug_selector(|| "st-guard".into())
                            .text_color(c(Token::Ink2))
                            .child(AREA_LINKS_ONLY),
                    )
                })
                .child(focusable(
                    link("st-show", "Show all links").on_click(cx.listener(|w, _, _, cx| {
                        w.gx.show_all = true;
                        cx.notify();
                    })),
                    4.,
                ));
        }
        if phone {
            // the phone's line is the one thing in the strip: a second flex spacer would split
            // the room with it and leave the ellipsis half-way (QA 57)
            row
        } else {
            // In the room left over, or not at all: it wraps under the strut, out of the strip.
            row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(LINE))
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .overflow_hidden()
                    .line_height(px(LINE))
                    .child(div().h(px(LINE)))
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "st-device".into())
                            .child("on this device"),
                    ),
            )
        }
    }

    /// The whole Graph screen, in place of the editor.
    pub(crate) fn gx_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.gx_need_similar(cx);
        let st = self.graph.read(cx).status();
        let notes = st.notes;
        let ready = notes >= 2;
        let scene = self.gx_scene(cx);
        // the bars and the strip are cached views; the canvas and the overlays too (page.rs)
        let top = self.gx_cached_top(cx);
        let mode = self.gx.mode;
        let second = match mode {
            // the phone has no chip row: the same chips sit in the filters sheet
            Mode::Graph | Mode::Table if self.gx_touch_phone() => div().into_any_element(),
            Mode::Graph | Mode::Table => {
                // Item 2: the row's bottom border crosses the whole window. The chips
                // themselves still fit the canvas column beside the side panel (the
                // cached row is paged to the pane minus the panel, page.rs); only the
                // reserved empty strip that stopped the line at the panel's edge goes.
                self.gx_cached_chips(cx)
            }
            Mode::Tensions if self.gx_touch_phone() => div().into_any_element(),
            Mode::Tensions => self.gx_view_row(cx).into_any_element(),
        };
        let body: AnyElement = match (mode, scene.clone()) {
            (Mode::Tensions, _) => self.gx_tensions(window, cx),
            (Mode::Table, Some(s)) => {
                // Item 40: the phone's filter button opens its sheet over the Table
                // too (it was only wired over the canvas).
                let table = self.gx_table(&s, window, cx);
                let sheet = (self.gx.filters && self.gx_touch_phone())
                    .then(|| self.gx_filter_sheet(ready, cx));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(table)
                    .children(sheet)
                    .into_any_element()
            }
            (_, _) if !ready => self.gx_empty(notes, cx),
            // nothing connects: only the empty state, the notes are not drawn as dots
            (_, Some(s)) if s.connected() == 0 => self.gx_empty(notes, cx),
            (_, Some(s)) => {
                let host = self.gx_canvas(cx);
                // wide layouts: the side panel (or the loose list in its place) is a cached view; a phone's sheet and
                // a tablet's drawer are drawn here, over the scrim
                let side = if !(self.gx_touch_phone() || self.gx_drawer()) {
                    self.gx_has_side(&s)
                        .then(|| self.gx_cached_side(window, cx))
                } else if self.gx.loose_open {
                    Some(self.gx_loose_panel(&s, window, cx))
                } else {
                    self.gx
                        .selected
                        .clone()
                        .filter(|p| s.by_path.contains_key(p))
                        .filter(|_| self.gx.picked)
                        .map(|p| self.gx_side(&p, window, cx))
                };
                // the drawer's flat scrim (design/mockup-ideas.html, frame tablet-portrait-graph): one tap closes it
                let scrim = (side.is_some() && self.gx_drawer()).then(|| {
                    div()
                        .id("gx-scrim")
                        .absolute()
                        .inset_0()
                        .bg(crate::design::color::overlay())
                        .occlude()
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.gx.picked = false;
                            w.gx.loose_open = false;
                            cx.notify();
                        }))
                });
                let sheet = (self.gx.filters && self.gx_touch_phone())
                    .then(|| self.gx_filter_sheet(ready, cx));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(host)
                    .children(sheet)
                    .children(scrim)
                    .children(side)
                    .into_any_element()
            }
            _ => div().flex_1().into_any_element(),
        };
        // Item 3 (round 3): on a phone in Table mode the table's own footer line
        // is the one status line; the strip would sit under it as a second.
        let strip = if self.gx_touch_phone() && mode == Mode::Table {
            div().into_any_element()
        } else {
            self.gx_cached_strip(cx)
        };
        let toast = self.gx_toast(cx);
        let slide = crate::delu_mobile::metrics::slide();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper))
            .round_page()
            .child(top)
            .child(crate::design::motion::slide_x(slide, second))
            .child(crate::design::motion::slide_x(
                slide,
                div().flex_1().min_h_0().flex().flex_col().child(body),
            ))
            .child(strip)
            .children(toast)
            .into_any_element()
    }

    /// The Graph's strip: the list's last line in the same words, with
    /// the same button and the same × state. A build that cannot find similar notes says so.
    pub(crate) fn gx_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.gx_notice_shows() {
            return None;
        }
        let touch = self.gx_touch();
        let line = self.gx_end_line();
        let words = line.map_or(
            "Similar notes work only in the desktop app and on Android.",
            |l| l.words(),
        );
        // As tall as its button and a margin, and taller where the words wrap: never cut.
        let mut strip = div()
            .debug_selector(|| "gx-notice".into())
            .min_h(px(super::page::notice_h(touch)))
            .py(px(if touch { 6. } else { 3. }))
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(20.))
            .pr(px(10.))
            .bg(c(Token::Paper2))
            .border_b_1()
            .border_color(c(Token::Rule))
            .text_size(px(12.5))
            .text_color(c(Token::Ink2))
            .child(div().min_w_0().flex_1().child(words));
        if let Some(line) = line {
            strip = strip.child(focusable(
                btn("nt-on", line.button())
                    .debug_selector(|| "gx-notice-btn".into())
                    .flex_none()
                    .h(px(super::page::notice_btn_h(touch)))
                    .text_size(px(12.))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.gx_press_line(line, cx);
                        w.gx_line_not_in_list();
                    })),
                6.,
            ));
        }
        // Download now is no offer to put away.
        if !matches!(line, Some(EndLine::DownloadNow)) {
            strip = strip.child(focusable(
                div()
                    .id("nt-x")
                    .debug_selector(|| "gx-notice-x".into())
                    .flex_none()
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(6.))
                    .role(Role::Button)
                    .aria_label("Hide this line")
                    .child(icon("dl-x", 16., c(Token::Ink3)))
                    .on_click(cx.listener(move |w, _, _, cx| match line {
                        Some(line) => {
                            w.gx_hide_line(line, cx);
                            w.gx_line_not_in_list();
                        }
                        None => {
                            w.gx.notice_dismissed = true;
                            cx.notify();
                        }
                    })),
                6.,
            ));
        }
        Some(strip.into_any_element())
    }

    /// Whether the Graph's strip is up.
    fn gx_notice_shows(&self) -> bool {
        use crate::delu_sync::capability::{MeaningSearch, meaning_search};
        if meaning_search(self) == MeaningSearch::DesktopOnly {
            !self.gx.notice_dismissed
        } else {
            self.gx_end_line().is_some()
        }
    }

    /// First open with at least 12 notes (spec 6.16). Shown once: dismissing it is kept in the preferences.
    pub(crate) fn gx_onboarding(&self, notes: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.gx.onboarding_dismissed || crate::settings::prefs().graph.onboarded || notes < 12 {
            return None;
        }
        // a library with no areas gets the wording about loose notes; one with areas, the one about areas (never both)
        let loose = self
            .gx
            .scene
            .as_ref()
            .filter(|s| s.areas.is_empty() && !s.loose.is_empty() && s.connected() > 0)
            .map(|s| (s.connected(), s.loose.len()));
        let (heading, body, second) = match loose {
            Some((n, rest)) => (
                format!("{} notes connect so far", fmt_n(n)),
                format!(
                    "The other {} are loose, in a row at the bottom. Link one to another note (type @ or [[) and it joins the graph.",
                    fmt_n(rest)
                ),
                "Show loose notes",
            ),
            None => (
                "Your notes, grouped by how they connect".to_owned(),
                "Delu also finds notes that agree or disagree. Wrong? Change it on the line's card."
                    .to_owned(),
                "Show tensions",
            ),
        };
        // where Delu compares nothing (no AI, no yes yet, off) the card does not say it does
        let body = if loose.is_none() && !self.gx_delu_compares() {
            "Each line says how two notes connect. Wrong? Change it on the line's card.".to_owned()
        } else {
            body
        };
        let to_loose = loose.is_some();
        Some(
            div()
                // 320 wide, and 20 short of each edge on a phone narrower than that
                .mx(px(20.))
                .mt(px(16.))
                .max_w(px(320.))
                .debug_selector(|| "gx-onboarding".into())
                .p(px(16.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .shadow(crate::design::shadow::popover())
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .child(div().mt(px(2.)).flex_none().child(icon(
                            "dl-graph",
                            18.,
                            c(Token::Ink),
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .debug_selector(|| "gx-onboarding-title".into())
                                .text_size(px(14.5))
                                .line_height(px(20.))
                                .font_weight(FontWeight(650.))
                                .text_color(c(Token::Ink))
                                .child(heading),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .debug_selector({
                            let words = body.clone();
                            move || words
                        })
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(c(Token::Ink2))
                        .child(body),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child({
                            let b = btn("ob-tens", second).h(px(26.));
                            let b = if to_loose {
                                b
                            } else {
                                b.flex_row_reverse().child(kg_plum(20.))
                            };
                            let b = b.debug_selector(|| "ob-tens".into()).on_click(cx.listener(
                                move |w, _, _, cx| {
                                    w.gx_dismiss_onboarding(cx);
                                    if to_loose {
                                        w.gx_open_loose(cx);
                                    } else {
                                        w.gx_set_mode(Mode::Tensions, cx);
                                    }
                                    cx.notify();
                                },
                            ));
                            focusable(b, 6.)
                        })
                        .child(focusable(
                            btn_primary("ob-ok", "Got it")
                                .debug_selector(|| "ob-ok".into())
                                .h(px(26.))
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.gx_dismiss_onboarding(cx);
                                    cx.notify();
                                })),
                            6.,
                        )),
                )
                .into_any_element(),
        )
    }

    /// The first-open card is a one-time coach mark: it stays dismissed across launches.
    fn gx_dismiss_onboarding(&mut self, cx: &mut Context<Self>) {
        self.gx.onboarding_dismissed = true;
        self.set_pref(|p| p.graph.onboarded = true, cx);
    }

    /// The person found their way about (picked a note, or left the Graph): the card has done its
    /// job, and does not come back on the next load.
    pub(crate) fn gx_onboarding_done(&mut self, cx: &mut Context<Self>) {
        let shown = self.gx.scene.as_ref().is_some_and(|s| s.nodes.len() >= 12);
        if shown && !self.gx.onboarding_dismissed && !crate::settings::prefs().graph.onboarded {
            self.gx_dismiss_onboarding(cx);
        }
    }

    /// 0 or 1 note (spec 6.5).
    fn gx_empty(&self, notes: usize, cx: &mut Context<Self>) -> AnyElement {
        use crate::delu_graph::model::Phase;
        let phase = self.graph.read(cx).status().phase;
        // the first index of the library says so, instead of claiming there is nothing
        let indexing = matches!(phase, Phase::Loading | Phase::Building { .. }) && notes < 2;
        let (title, line) = if indexing {
            (
                super::panel::INDEXING,
                "The graph appears as soon as the first pass ends.".to_string(),
            )
        } else if notes >= 2 {
            (
                "Nothing to draw yet",
                format!(
                    "None of your {} notes connect yet. Link two together: type @ or [[ in one and pick the other, and the graph starts there.",
                    fmt_n(notes)
                ),
            )
        } else if notes == 1 {
            (
                "One note so far",
                "Write another note and link the two together: type @ or [[ in one and pick the other. The graph fills in as you go.".to_string(),
            )
        } else {
            (
                "Nothing to draw yet",
                "Write a few notes and link them together. In a note, type @ or [[ and pick one to link to. The graph fills in as you go."
                    .to_string(),
            )
        };
        div()
            .relative()
            .flex_1()
            .bg(c(Token::Paper))
            .flex()
            .justify_center()
            .items_center()
            .pb(px(60.))
            .child(gx_notice_block(
                empty_mark(indexing),
                c(Token::Paper3),
                c(Token::Ink2),
                title,
                line,
            ))
            .into_any_element()
    }

    /// Connections or the Graph is on screen: ask for similar notes, outside the draw.
    pub(crate) fn gx_need_similar(&mut self, cx: &mut Context<Self>) {
        // whether the files are here decides the words of the last line; looked up once
        self.similar_check(cx);
        if !self.similar_wants_load(cx) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |w, cx| w.similar_need(true, cx));
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn graph_embedder_on(&self) -> bool {
        self.graph_embedder().is_some()
    }
}

/// How long a peek card waits for the pointer after it leaves the line, and after it leaves the card.
const PEEK_BRIDGE: std::time::Duration = std::time::Duration::from_millis(700);
const PEEK_AFTER_CARD: std::time::Duration = std::time::Duration::from_millis(250);

/// The mark of the empty Graph: the worried one when nothing is found, the standard one while the notes are
/// still being indexed.
fn empty_mark(indexing: bool) -> &'static str {
    crate::delu_face::mark(!indexing)
}

/// A centred empty-state block (DESIGN.md empty states): a 44 px tile, a heading, one line of body.
pub(crate) fn gx_notice_block(
    icon_name: &'static str,
    tile: Hsla,
    ink: Hsla,
    title: &str,
    line: String,
) -> Div {
    div()
        // 360 wide, and never wider than what it stands in (a phone narrower than that)
        .w_full()
        .max_w(px(360.))
        .px(px(16.))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(6.))
        .text_color(c(Token::Ink2))
        .text_size(px(14.))
        // the icon tile pops in as the block arrives (design/motion.md, "Onboarding and empty states")
        .child(
            crate::design::motion::arrive(
                "gx-empty-tile",
                div()
                    .size(px(44.))
                    .mb(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(tile)
                    .child(icon(icon_name, 22., ink)),
            )
            .from(0., crate::design::motion::SHIFT_M)
            .pop(),
        )
        .child(
            crate::design::motion::arrive(
                "gx-empty-title",
                div()
                    .text_size(px(19.))
                    .font_weight(FontWeight(700.))
                    .text_color(c(Token::Ink))
                    .child(title.to_owned()),
            )
            .after(std::time::Duration::from_millis(60)),
        )
        .child(
            crate::design::motion::arrive("gx-empty-line", div().child(line))
                .after(std::time::Duration::from_millis(120)),
        )
}

/// 2014 as "2,014".
pub(crate) fn fmt_n(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The breadcrumb of the touch top bar: "Graph", then the view when it is not the graph itself.
/// A phone's bar has room for one word, so it shows the view's name alone, whole; the arrow
/// beside it goes back.
fn crumb_touch(mode: Mode, phone: bool, cx: &mut Context<Workspace>) -> Div {
    let tail = match mode {
        Mode::Tensions => Some("Tensions"),
        Mode::Graph | Mode::Table => None,
    };
    let crumb = crate::shell::chrome::crumb();
    match tail {
        None => crumb.child(crate::shell::chrome::crumb_title("Graph")),
        Some(t) if phone => {
            crumb.child(crate::shell::chrome::crumb_title_named(t, "gx-crumb-view"))
        }
        Some(t) => {
            let back = crate::shell::chrome::crumb_word("Graph")
                .id("gx-crumb-graph")
                .debug_selector(|| "gx-crumb-graph".into())
                .no_drag()
                .rounded(px(4.))
                .px(px(4.))
                .mx(px(-4.))
                .cursor_pointer()
                .hover(|s| s.text_color(c(Token::Ink)))
                .on_click(cx.listener(|w, _, _, cx| w.gx_set_mode(Mode::Graph, cx)));
            crumb
                // the crumb clips what runs past it: room for the ring round "Graph"
                .p(px(8.))
                .m(px(-8.))
                .child(focusable(back, 4.))
                .child(crate::shell::chrome::crumb_sep())
                .child(crate::shell::chrome::crumb_title(t))
        }
    }
}
#[cfg(test)]
mod empty_mark_tests {
    use super::empty_mark;

    #[test]
    fn an_empty_graph_wears_the_worried_mark_and_indexing_the_standard_one() {
        assert_eq!(empty_mark(false), crate::delu_face::mark(true));
        assert_eq!(empty_mark(true), crate::delu_face::mark(false));
    }
}
/// The graph strip's factual line, before the caller adds the consent, scope, guard and hidden hints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusLineState {
    pub(crate) notes: usize,
    pub(crate) areas: usize,
    pub(crate) total: usize,
    pub(crate) shown: usize,
    /// Title, depth and connections of the focused note.
    pub(crate) focus: Option<(String, u8, usize)>,
    /// Phone strip: the long forms (the focus title, "shown of" and the library counts
    /// beside a focus) are dropped so the whole line fits a 360 px strip without an
    /// ellipsis.
    pub(crate) short: bool,
}

pub(crate) fn status_line(s: &StatusLineState) -> Vec<String> {
    let mut left = Vec::new();
    if let Some((title, depth, conn)) = &s.focus {
        // Items 8/21: the focused note's own count replaces the library's, in
        // plain words ("1 step out", "9 connections") with no second, contradicting
        // note count beside the library total.
        if !s.short {
            left.push(title.clone());
        }
        left.push(format!(
            "{} step{} out",
            depth,
            if *depth == 1 { "" } else { "s" }
        ));
        left.push(format!(
            "{} connection{}",
            fmt_n(*conn),
            if *conn == 1 { "" } else { "s" }
        ));
        return left;
    }
    left.push(format!(
        "{} note{}",
        fmt_n(s.notes),
        if s.notes == 1 { "" } else { "s" }
    ));
    if s.areas > 0 && !s.short {
        left.push(format!("{} areas", fmt_n(s.areas)));
    }
    if s.total > s.shown && !s.short {
        left.push(format!(
            "{} connections shown of {}",
            fmt_n(s.shown),
            fmt_n(s.total)
        ));
    } else {
        left.push(format!(
            "{} connection{}",
            fmt_n(s.shown),
            if s.shown == 1 { "" } else { "s" }
        ));
    }
    left
}

#[cfg(test)]
mod status_line_tests {
    use super::{StatusLineState, status_line};

    #[test]
    fn a_library_says_its_notes_areas_and_connections() {
        let line = status_line(&StatusLineState {
            notes: 412,
            areas: 9,
            total: 12,
            shown: 12,
            focus: None,
            short: false,
        })
        .join(" \u{b7} ");
        assert_eq!(line, "412 notes \u{b7} 9 areas \u{b7} 12 connections");
    }

    #[test]
    fn a_focus_names_the_focus_and_its_connections() {
        let line = status_line(&StatusLineState {
            notes: 2014,
            areas: 41,
            total: 6880,
            shown: 6880,
            focus: Some(("Stop making cities build parking".into(), 1, 12)),
            short: false,
        })
        .join(" \u{b7} ");
        // Item 8/21: no "focus:"/"depth" internal words, and no second note count
        // beside the library's: the focused note's own count says it plainly.
        assert_eq!(
            line,
            "Stop making cities build parking \u{b7} 1 step out \u{b7} 12 connections"
        );
    }

    #[test]
    fn a_filter_says_how_many_connections_it_hides() {
        let line = status_line(&StatusLineState {
            notes: 2014,
            areas: 41,
            total: 19210,
            shown: 6880,
            focus: None,
            short: false,
        })
        .join(" \u{b7} ");
        assert_eq!(
            line,
            "2,014 notes \u{b7} 41 areas \u{b7} 6,880 connections shown of 19,210"
        );
    }

    #[test]
    fn the_short_line_drops_the_focus_title_and_shown_of() {
        let line = |focus| {
            status_line(&StatusLineState {
                notes: 2014,
                areas: 41,
                total: 19210,
                shown: 6880,
                focus,
                short: true,
            })
            .join(" ")
        };
        let title = "Stop making cities build parking";
        let focused = line(Some((title.into(), 3, 12)));
        assert!(focused.contains('3') && focused.contains("12"), "{focused}");
        for left_out in [title, "2,014", "6,880", "19,210"] {
            assert!(!focused.contains(left_out), "{focused}");
        }
        let plain = line(None);
        assert!(
            plain.contains("2,014") && plain.contains("6,880"),
            "{plain}"
        );
        assert!(
            !plain.contains("41") && !plain.contains("19,210"),
            "{plain}"
        );
    }
}
