//! The Graph screen (spec 6.4 to 6.11, mockup frames 5 to 11): top bar, relation chips, the canvas, the side panel and the
//! status strip. The canvas draws only when something changed: no animation loop, no timer (CONSTITUTION articles 2 and 4).

use std::collections::HashSet;

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::atoms::{btn, btn_primary, c, icon_btn, kbd, kbd_s, kg_plum, mono, num, sample};
use super::panel::{PANEL_W, folder_of};
use super::scene::{
    ALL_ON, Camera, Filter, ONLY_TENSIONS, Params, PathMark, hit_area, hit_edge, hit_node, short,
};
use super::{Mode, PathState, paint};
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::icon;
use crate::theme;
use crate::ui::TitleBarExt;

impl Workspace {
    fn gx_chip_button(
        &self,
        f: Filter,
        keys: bool,
        available: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.gx.mask & f.bit() != 0;
        let (bg, fg) = if !available {
            (c(Token::Paper), c(Token::Ink4))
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
        div()
            .id(SharedString::from(format!("fc-{n}")))
            .h(px(if self.gx_touch() { 36. } else { 24. }))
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
                    .child(sample(f, false, 28., bg)),
            )
            .child(f.label())
            .when(keys, |d| {
                d.child(
                    kbd_s(n.to_string(), c(Token::Ink3)).border_color(gpui::transparent_black()),
                )
            })
            .when(available, |d| {
                d.on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.toggle(f);
                    cx.notify();
                }))
            })
    }

    fn gx_top_bar(&self, props: usize, tens: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let mode = self.gx.mode;
        let tchip = |id: &'static str,
                     label: &str,
                     count: usize,
                     on: bool,
                     plum_tile: bool,
                     m: Mode,
                     cx: &mut Context<Self>| {
            div()
                .id(id)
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
                .child(if plum_tile {
                    kg_plum(20.).into_any_element()
                } else {
                    div()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(c(Token::Ink4))
                        .child(icon("dl-plus", 12., c(Token::Ink3)))
                        .into_any_element()
                })
                .child(label.to_owned())
                .child(num(count.to_string()))
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.mode = if w.gx.mode == m { Mode::Graph } else { m };
                    w.gx.card = 0;
                    cx.notify();
                }))
        };
        let table = mode == Mode::Table;
        let layout_class = crate::delu_mobile::metrics::current();
        if layout_class != crate::delu_mobile::Layout::Wide {
            let back = div()
                .id("gx-back")
                .size(px(44.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .cursor_pointer()
                .child(icon("chevron-left", 20., c(Token::Ink2)))
                .on_click(cx.listener(|w, _, window, cx| w.gx_close(window, cx)));
            let phone = layout_class == crate::delu_mobile::Layout::Compact;
            let tabs = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(props > 0, |d| {
                    d.child(tchip(
                        "tb-props",
                        "Proposed",
                        props,
                        mode == Mode::Proposed,
                        false,
                        Mode::Proposed,
                        cx,
                    ))
                })
                .child(tchip(
                    "tb-tens",
                    "Tensions",
                    tens,
                    mode == Mode::Tensions,
                    true,
                    Mode::Tensions,
                    cx,
                ));
            return div()
                .id("gx-top")
                .h(px(48.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(4.
                    + crate::design::chrome::bar_clear(
                        crate::delu_mobile::metrics::beside(),
                    )))
                .pr(px(10.))
                .border_b_1()
                .border_color(c(Token::Rule))
                .child(back)
                .child(crumb_touch(mode))
                .child(div().flex_1())
                .when(phone && matches!(mode, Mode::Graph | Mode::Table), |d| {
                    // the relation chips live in a sheet on the phone (spec 6.13)
                    d.child(
                        icon_btn("gx-filters", "dl-filter")
                            .size(px(44.))
                            .when(self.gx.filters, |d| d.bg(c(Token::Paper3)))
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.filters = !w.gx.filters;
                                cx.notify();
                            })),
                    )
                })
                .when(!phone, |d| {
                    d.child(
                        div()
                            .id("gx-table-toggle")
                            .h(px(36.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::Rule2))
                            .bg(if table {
                                c(Token::Paper3)
                            } else {
                                c(Token::Raised)
                            })
                            .text_size(px(13.))
                            .font_weight(FontWeight(600.))
                            .cursor_pointer()
                            .child(icon("dl-table", 14., c(Token::Ink2)))
                            .child("Table")
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx.mode = if table { Mode::Graph } else { Mode::Table };
                                cx.notify();
                            })),
                    )
                })
                .child(tabs);
        }
        let layout = div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Paper2))
            .child(
                div()
                    .id("lay-links")
                    .h(px(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .when(!table, |d| {
                        d.bg(c(Token::Raised)).font_weight(FontWeight(650.))
                    })
                    .when(table, |d| {
                        d.font_weight(FontWeight(550.)).text_color(c(Token::Ink2))
                    })
                    .child("Links")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.gx.mode = Mode::Graph;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .h(px(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight(550.))
                    .text_color(c(Token::Ink4))
                    .child("Meaning"),
            )
            .child(
                div()
                    .id("lay-table")
                    .h(px(22.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .when(table, |d| {
                        d.bg(c(Token::Raised)).font_weight(FontWeight(650.))
                    })
                    .when(!table, |d| {
                        d.font_weight(FontWeight(550.)).text_color(c(Token::Ink2))
                    })
                    .child(icon("dl-table", 14., c(Token::Ink2)))
                    .child("Table")
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.gx.mode = Mode::Table;
                        cx.notify();
                    })),
            );
        let find = div()
            .id("gx-find")
            .w(px(220.))
            .h(px(28.))
            .pl(px(8.))
            .pr(px(6.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(Token::Rule3))
            .bg(c(Token::Paper))
            .text_size(px(12.5))
            .text_color(c(Token::Ink3))
            .child(icon("dl-search", 16., c(Token::Ink3)))
            .child("Find a note")
            .child(div().ml_auto().child(kbd("/")));
        let scope = div()
            .id("gx-scope")
            .h(px(28.))
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .text_size(px(12.5))
            .font_weight(FontWeight(600.))
            .child("All notes")
            .child(icon("dl-chev-d", 16., c(Token::Ink3)));
        // the first segment goes back to the graph, as Esc does
        let back = |cx: &mut Context<Self>| {
            div()
                .id("gx-crumb-graph")
                .px(px(4.))
                .mx(px(-4.))
                .rounded(px(4.))
                .text_color(c(Token::Ink3))
                .cursor_pointer()
                .hover(|s| s.bg(c(Token::Paper3)).text_color(c(Token::Ink)))
                .child("Graph")
                .on_click(cx.listener(|w, _, _, cx| {
                    w.gx.mode = Mode::Graph;
                    cx.notify();
                }))
        };
        let crumb = match mode {
            Mode::Graph | Mode::Table => div()
                .text_size(px(13.))
                .font_weight(FontWeight(650.))
                .child("Graph"),
            Mode::Tensions => div()
                .flex()
                .gap(px(8.))
                .items_center()
                .text_size(px(13.))
                .child(back(cx))
                .child(icon("dl-chev-r", 16., c(Token::Ink3)))
                .child(div().font_weight(FontWeight(650.)).child("Tensions")),
            Mode::Proposed => div()
                .flex()
                .gap(px(8.))
                .items_center()
                .text_size(px(13.))
                .child(back(cx))
                .child(icon("dl-chev-r", 16., c(Token::Ink3)))
                .child(div().font_weight(FontWeight(650.)).child("Proposed")),
        };
        div()
            .id("gx-top")
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(crate::design::chrome::bar_lead(
                crate::delu_mobile::sidebar_at_left(self.sidebar_open),
                20.,
            ))
            .pr(px(14.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .title_bar()
            .children((!self.gx_touch()).then(|| self.nav_arrows(false, cx)))
            .child(crumb)
            .child(scope)
            .child(find)
            .child(layout)
            .child(div().flex_1())
            .when(props > 0, |d| {
                d.child(tchip(
                    "tb-props",
                    "Proposed",
                    props,
                    mode == Mode::Proposed,
                    false,
                    Mode::Proposed,
                    cx,
                ))
            })
            .child(tchip(
                "tb-tens",
                "Tensions",
                tens,
                mode == Mode::Tensions,
                true,
                Mode::Tensions,
                cx,
            ))
            .child(icon_btn("gx-more", "dots"))
    }

    fn gx_filter_row(&self, ready: bool, cx: &mut Context<Self>) -> Div {
        let keys = !self.gx_touch();
        let only = self.gx.only_tensions();
        div()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(20.))
            .pr(px(14.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .whitespace_nowrap()
            // the relation chips scroll sideways when the canvas is narrow; "Only tensions" stays in view beside them
            .child(
                div()
                    .id("gx-chips")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .overflow_x_scroll()
                    .children(Filter::ALL.into_iter().map(|f| {
                        self.gx_chip_button(f, keys && ready, ready, cx)
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .id("fc-only")
                    .ml(px(6.))
                    .h(px(24.))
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
                    .when(keys, |d| {
                        d.child(kbd_s("T", c(Token::Ink3)).border_color(gpui::transparent_black()))
                    })
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.gx.mask = if w.gx.only_tensions() {
                            ALL_ON
                        } else {
                            ONLY_TENSIONS
                        };
                        cx.notify();
                    })),
            )
    }

    pub(crate) fn gx_touch_phone(&self) -> bool {
        crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
    }

    /// The phone's filters sheet: the relation chips (each carries its line, so it is also the legend),
    /// the "Only tensions" preset, what is hidden, and Done.
    fn gx_filter_sheet(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        let hidden = Filter::ALL
            .iter()
            .filter(|f| self.gx.mask & f.bit() == 0)
            .count();
        let only = self.gx.only_tensions();
        let summary = match hidden {
            0 => "Nothing hidden".to_owned(),
            1 => "1 type hidden".to_owned(),
            n => format!("{n} types hidden"),
        };
        div()
            .id("gx-filters-sheet")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .px(px(16.))
            .pb(px(16.))
            .bg(c(Token::Paper))
            .rounded_t(px(16.))
            .border_t_1()
            .border_color(c(Token::Rule2))
            .shadow(crate::design::shadow::popover())
            .occlude()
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
                    .child(btn("gx-filters-reset", "Reset").on_click(cx.listener(
                        |w, _, _, cx| {
                            w.gx.mask = ALL_ON;
                            cx.notify();
                        },
                    ))),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .font_family(mono())
                    .text_color(c(Token::Ink3))
                    .pb(px(8.))
                    .child("Show these relations"),
            )
            .child(
                div().flex().flex_wrap().gap(px(8.)).children(
                    Filter::ALL
                        .into_iter()
                        .map(|f| self.gx_chip_button(f, false, ready, cx).into_any_element()),
                ),
            )
            .child(
                div().mt(px(10.)).child(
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
                ),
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
                    .child(div().flex_1())
                    .child(btn_primary("gx-filters-done", "Done").on_click(cx.listener(
                        |w, _, _, cx| {
                            w.gx.filters = false;
                            cx.notify();
                        },
                    ))),
            )
            .into_any_element()
    }

    /// Medium width (portrait tablet): one pane, so the selected note's panel is a drawer.
    pub(crate) fn gx_drawer(&self) -> bool {
        crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Medium
    }

    pub(crate) fn gx_touch(&self) -> bool {
        crate::delu_mobile::metrics::current() != crate::delu_mobile::Layout::Wide
    }

    /// The canvas: an element that computes its frame from its own bounds and paints it.
    fn gx_canvas(
        &mut self,
        scene: std::rc::Rc<super::scene::Scene>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self
            .gx
            .selected
            .as_ref()
            .and_then(|p| scene.by_path.get(p).copied());
        self.gx.revealing.set(false);
        let path = self.gx_path_mark(&scene, cx);
        // frames only while something moves: a layout settling, a path being drawn, a hover fading
        let draw = self.gx.drawn.as_ref().and_then(|(id, at)| {
            let t = crate::design::motion::since(*at).as_secs_f32()
                / crate::design::motion::MEDIUM.as_secs_f32();
            (t < 1. && crate::design::motion::full())
                .then(|| (id.clone(), crate::design::motion::ease_out(t)))
        });
        if draw.is_none() && self.gx.drawn.is_some() {
            self.gx.drawn = None;
        }
        if scene.settling() || self.gx.revealing.get() || self.gx.hover.moving() || draw.is_some() {
            window.request_animation_frame();
        }
        let hover_fade = self.gx.hover.level();
        let hover_set: Option<HashSet<u32>> = self
            .gx
            .hover
            .node()
            .filter(|_| selected.is_none())
            .map(|h| scene.neighbourhood(h, 1, self.gx.mask));
        let (mask, show_all, depth) = (self.gx.mask, self.gx.show_all, self.gx.depth);
        let (cam_cell, frame_cell, origin_cell, size_cell) = (
            self.gx.cam.clone(),
            self.gx.frame.clone(),
            self.gx.origin.clone(),
            self.gx.size.clone(),
        );
        let touch = self.gx_touch();
        let sc = scene.clone();
        let focus: Option<HashSet<u32>> = selected.map(|s| sc.neighbourhood(s, depth, mask));
        let paint_el = canvas(
            |_, _, _| (),
            move |b, _, window, cx| {
                let size = [f32::from(b.size.width), f32::from(b.size.height)];
                size_cell.set(size);
                origin_cell.set([f32::from(b.origin.x), f32::from(b.origin.y)]);
                let cam = cam_cell.get().unwrap_or_else(|| {
                    // The design frames (desktop-graph-10, desktop-graph-2000) open at "fit": the whole
                    // library in view, the current note highlighted. A big library reads as area discs
                    // there, and the current note's area is the one that is open. Opening zoomed on the
                    // note left the rest far off screen ("I don't see the graph").
                    let cam = scene.fit(size, 72.);
                    cam_cell.set(Some(cam));
                    cam
                });
                let p = Params {
                    cam,
                    size,
                    mask,
                    selected,
                    focus: focus.as_ref(),
                    path: path.as_ref().filter(|m: &&PathMark| !m.nodes.is_empty()),
                    show_all,
                    touch,
                    hover: hover_set.as_ref().map(|s| (s, hover_fade)),
                    draw: draw.as_ref().map(|(id, t)| (id, *t)),
                };
                let frame = scene.frame(&p);
                window.paint_quad(fill(b, c(Token::Paper)));
                paint::paint_frame(&frame, b.origin, window, cx);
                *frame_cell.borrow_mut() = Some(frame);
            },
        )
        .absolute()
        .inset_0();
        div()
            .id("gx-canvas")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(c(Token::Paper))
            .child(paint_el)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, ev: &MouseDownEvent, _, cx| {
                    if let Some(cam) = w.gx.cam.get() {
                        w.gx.drag = Some((
                            [f32::from(ev.position.x), f32::from(ev.position.y)],
                            cam,
                            false,
                        ));
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, _, cx| w.gx_mouse_move(ev, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|w, ev: &MouseUpEvent, window, cx| w.gx_mouse_up(ev, window, cx)),
            )
            // two-finger scroll and the mouse wheel: scrolling up zooms in, about the pointer
            .on_scroll(cx.listener(|w, ev: &ScrollEvent, _, cx| {
                let dy = match ev.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(l) => l.y * 16.,
                };
                let at = w.gx_local(ev.position);
                let fine = ev.modifiers.control || ev.modifiers.platform;
                w.gx_zoom(Camera::wheel_factor(dy, fine), Some(at), cx);
            }))
            // a trackpad pinch (macOS magnify), about the pointer
            .on_pinch(cx.listener(|w, ev: &PinchEvent, _, cx| {
                let at = w.gx_local(ev.position);
                w.gx_zoom(Camera::pinch_factor(ev.delta), Some(at), cx);
            }))
    }

    fn gx_local(&self, p: Point<Pixels>) -> [f32; 2] {
        let o = self.gx.origin.get();
        [f32::from(p.x) - o[0], f32::from(p.y) - o[1]]
    }

    fn gx_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let at = [f32::from(ev.position.x), f32::from(ev.position.y)];
        if let Some((start, cam, moved)) = self.gx.drag {
            let (dx, dy) = (at[0] - start[0], at[1] - start[1]);
            if moved || dx.abs() + dy.abs() > 3. {
                self.gx.touched = true;
                self.gx.cam.set(Some(Camera {
                    x: cam.x - dx / cam.zoom,
                    y: cam.y - dy / cam.zoom,
                    zoom: cam.zoom,
                }));
                self.gx.drag = Some((start, cam, true));
                cx.notify();
            }
            return;
        }
        let l = self.gx_local(ev.position);
        let hit = self.gx.frame.borrow().as_ref().and_then(|f| {
            if hit_node(f, l, 12.).is_some() {
                None
            } else {
                hit_edge(f, l, 5.)
            }
        });
        // a note under the pointer: the others fade to a faint ink (not while one is selected)
        let over = self
            .gx
            .frame
            .borrow()
            .as_ref()
            .and_then(|f| hit_node(f, l, 8.))
            .filter(|_| !self.gx_touch());
        if self.gx.hover.set(over) {
            cx.notify();
        }
        if hit != self.gx.hover_edge {
            self.gx.hover_edge = hit;
            self.gx.peek = hit;
            cx.notify();
        }
    }

    fn gx_mouse_up(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some((_, _, moved)) = self.gx.drag.take() else {
            return;
        };
        if moved {
            cx.notify();
            return;
        }
        let l = self.gx_local(ev.position);
        let slop = if self.gx_touch() { 24. } else { 12. };
        let (node, area, edge) = {
            let f = self.gx.frame.borrow();
            let Some(f) = f.as_ref() else { return };
            (hit_node(f, l, slop), hit_area(f, l), hit_edge(f, l, 6.))
        };
        let scene = self.gx.scene.clone();
        if let (Some(n), Some(s)) = (node, &scene) {
            let path = s.nodes[n as usize].key.as_str().to_owned();
            self.gx_select(Some(path), cx);
        } else if let (Some(a), Some(s)) = (area, &scene) {
            if let Some(ar) = s.areas.iter().find(|x| x.id == a) {
                let size = self.gx.size.get();
                let zoom = (160. / (ar.r * 2.)).max(self.gx.cam.get().map_or(1., |c| c.zoom)) * 1.3;
                let _ = size;
                self.gx.cam.set(Some(Camera {
                    x: ar.c[0],
                    y: ar.c[1],
                    zoom,
                }));
                cx.notify();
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

    pub(crate) fn gx_zoom(&mut self, f: f32, at: Option<[f32; 2]>, cx: &mut Context<Self>) {
        let Some(cam) = self.gx.cam.get() else { return };
        let size = self.gx.size.get();
        let at = at.unwrap_or([size[0] / 2., size[1] / 2.]);
        self.gx.touched = true;
        self.gx.cam.set(Some(cam.zoom_at(f, at, size)));
        cx.notify();
    }

    /// The overlays on the canvas: zoom buttons, the loose notes pill.
    fn gx_overlays(
        &self,
        scene: &super::scene::Scene,
        cam: Option<Camera>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // a library with no areas keeps its loose notes in a row along the bottom (expanded and wide windows);
        // otherwise they wait in the pill
        let loose = scene.loose.len();
        let as_row = scene.areas.is_empty() && !self.gx_touch() && scene.connected() > 0;
        let zb = |id: &'static str, name: &'static str, f: Option<f32>, cx: &mut Context<Self>| {
            div()
                .id(id)
                .size(px(32.))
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
                        w.gx.cam.set(None);
                        w.gx.selected = None;
                        cx.notify();
                    }
                }))
        };
        let pct = cam.map_or(100, |c| (c.zoom * 100.).round() as i32);
        let mut v = vec![
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(120.))
                .w(px(34.))
                .text_center()
                .font_family(mono())
                .text_size(px(11.))
                .text_color(c(Token::Ink3))
                .child(format!("{pct}%"))
                .into_any_element(),
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                .flex()
                .flex_col()
                .rounded(px(6.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .overflow_hidden()
                .child(zb("z-in", "dl-plus", Some(1.3), cx))
                .child(div().h(px(1.)).bg(c(Token::Rule)))
                .child(zb("z-out", "dl-minus", Some(1. / 1.3), cx))
                .child(div().h(px(1.)).bg(c(Token::Rule)))
                .child(zb("z-fit", "dl-fit", None, cx))
                .into_any_element(),
        ];
        if as_row && loose > 0 {
            v.push(self.gx_loose_row(scene, cx));
        } else if loose > 0 {
            v.push(
                div()
                    .id("gx-loose-pill")
                    .absolute()
                    .left(px(20.))
                    .bottom(px(16.))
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
                    .child(num(loose.to_string()))
                    .into_any_element(),
            );
        }
        v
    }

    /// The peek card on a line (spec 6.9): the relation, the two quotes, where it comes from.
    fn gx_peek(&self, scene: &super::scene::Scene, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = &scene.edges[self.gx.peek? as usize];
        let (a, b) = (&scene.nodes[e.a as usize], &scene.nodes[e.b as usize]);
        let g = self.graph.read(cx);
        let view = e
            .rels
            .iter()
            .find_map(|r| g.engine().and_then(|en| en.edge(&r.1)))?;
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
        let src = match view.origin {
            delu_graph::Origin::Authored => "from your link".to_owned(),
            delu_graph::Origin::Computed => format!("found by meaning \u{b7} {:.2}", view.weight),
            _ => format!("from Delu, {}", super::day_month(view.at)),
        };
        let derived = !matches!(view.origin, delu_graph::Origin::Authored);
        let id = view.id.clone();
        let sz = self.gx.size.get();
        Some(
            div()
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
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(14.))
                        .font_weight(FontWeight(700.))
                        .child(sample(Filter::of(view.ty), false, 28., c(Token::Raised)))
                        .child(super::panel::capitalise(&view.label)),
                )
                .children(
                    quotes
                        .into_iter()
                        .map(|(t, q)| super::panel::quote(&t, &q, 3).into_any_element()),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(src),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .mt(px(6.))
                        .when(derived, |d| {
                            d.child(
                                btn("pk-no", "Not related")
                                    .h(px(26.))
                                    .px(px(8.))
                                    .text_size(px(12.))
                                    .child(kbd_s("D", c(Token::Ink3)))
                                    .on_click(cx.listener(move |w, _, _, cx| {
                                        w.gx_dismiss(&id, cx);
                                        w.gx.peek = None;
                                    })),
                            )
                        })
                        .child(
                            btn("pk-open", "Open note")
                                .h(px(26.))
                                .px(px(8.))
                                .text_size(px(12.))
                                .child(kbd_s("\u{21b5}", c(Token::Ink3))),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The side panel of a selected note (spec 6.4): title, actions, the compass, the connections.
    fn gx_side(&mut self, me: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let phone_sheet =
            crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let drawer = self.gx_drawer();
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
        let head = div()
            .flex_none()
            .p(px(16.))
            .pt(px(14.))
            .pb(px(12.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .flex()
            .flex_col()
            .child(
                div()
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
                    .gap(px(5.))
                    .items_center()
                    .child(
                        btn_primary("sp-open", "Open note")
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            .child(kbd_s("\u{21b5}", c(Token::Paper3)))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&me_o, window, cx)
                            })),
                    )
                    .child(
                        btn("sp-focus", "Focus")
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            .child(kbd_s("\u{2423}", c(Token::Ink3)))
                            .on_click(cx.listener(|w, _, _, cx| {
                                if let (Some(s), Some(sel)) =
                                    (w.gx.scene.clone(), w.gx.selected.clone())
                                    && let Some(ix) = s.by_path.get(&sel)
                                {
                                    let z = w.gx.cam.get().map_or(1.5, |c| c.zoom.max(1.5));
                                    w.gx.cam.set(Some(s.centre_on(*ix, z)));
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        btn("sp-path", "Path from here")
                            .h(px(26.))
                            .px(px(7.))
                            .text_size(px(12.))
                            .child(kbd_s("P", c(Token::Ink3)))
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx.path = Some(PathState {
                                    from: Some(me2.clone()),
                                    picking: true,
                                    ..Default::default()
                                });
                                cx.notify();
                            })),
                    ),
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
                        div()
                            .flex()
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::Rule2))
                            .bg(c(Token::Paper2))
                            .children((1u8..=3).map(|d| {
                                div()
                                    .id(SharedString::from(format!("dp-{d}")))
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
                                    .child(d.to_string())
                                    .on_click(cx.listener(move |w, _, _, cx| {
                                        w.gx.depth = d;
                                        cx.notify();
                                    }))
                                    .into_any_element()
                            })),
                    )
                    .child(kbd("["))
                    .child(kbd("]")),
            );
        let body: AnyElement = if path_on {
            self.gx_chain(cx)
        } else {
            let compass = self
                .gx_compass(me, PANEL_W, 250., true, cx)
                .border_b_1()
                .border_color(c(Token::Rule));
            let groups = self.gx_groups(me, cx);
            div()
                .id("gx-side-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.gx.list_scroll)
                .flex()
                .flex_col()
                .child(compass)
                .child(
                    div()
                        .px(px(16.))
                        .pr(px(12.))
                        .flex()
                        .flex_col()
                        .children(groups),
                )
                .into_any_element()
        };
        div()
            .id("gx-side")
            .flex()
            .flex_col()
            .flex_none()
            .min_h_0()
            .bg(c(Token::Paper))
            // a phone gets the selected note as a sheet over the foot of the canvas (design/ideas/phone-graph.png)
            .when(!phone_sheet, |d| {
                d.w(px(PANEL_W))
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
                .child("Click a note on the graph, or type its name in the search field.")
                .child(
                    btn("pp-cancel", "Cancel").on_click(cx.listener(|w, _, _, cx| {
                        w.gx.path = None;
                        cx.notify();
                    })),
                )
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
        let note = direct.then(|| div().mt(px(12.)).text_size(px(12.5)).text_color(c(Token::Ink3)).child("These two also pull against each other directly. That line is left out here, so the path shows what else joins them."));
        div()
            .id("gx-chain")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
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
                    .child(btn("pp-another", "Another route").on_click(cx.listener(
                        |w, _, _, cx| {
                            if let Some(ps) = w.gx.path.as_mut() {
                                ps.route += 1;
                            }
                            w.gx_another_route(cx);
                        },
                    )))
                    .child(
                        btn("pp-clear", "Clear path").on_click(cx.listener(|w, _, _, cx| {
                            w.gx.path = None;
                            cx.notify();
                        })),
                    ),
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
    fn gx_status(&self, scene: Option<&super::scene::Scene>, cx: &mut Context<Self>) -> Div {
        let st = self.graph.read(cx).status();
        let mut left: Vec<String> = Vec::new();
        let frame = self.gx.frame.borrow();
        let hidden = Filter::ALL
            .iter()
            .filter(|f| self.gx.mask & f.bit() == 0)
            .count();
        let (conn, lines) = scene.map_or((0, 0), |s| (s.connections, s.edges.len()));
        let (connected, loose) = scene.map_or((0, 0), |s| (s.connected(), s.loose.len()));
        let building = match st.phase {
            crate::delu_graph::model::Phase::Building { done, total } => Some((done, total)),
            _ => None,
        };
        left.push(format!(
            "{} note{}",
            crate::delu_graph::ui::fmt_n(st.notes),
            if st.notes == 1 { "" } else { "s" }
        ));
        // when loose notes outnumber the connected ones the strip counts both sides
        if loose > connected && connected > 0 {
            left.push(format!(
                "{} connected \u{b7} {} loose",
                crate::delu_graph::ui::fmt_n(connected),
                crate::delu_graph::ui::fmt_n(loose)
            ));
        }
        if let Some((d, t)) = building {
            left.push(format!("Reading notes for meaning \u{b7} {d} of {t}"));
        } else {
            if st.areas > 0 {
                left.push(format!("{} areas", st.areas));
            }
            if let Some(sel) = &self.gx.selected {
                let t = self
                    .entries
                    .iter()
                    .find(|e| e.meta.rel.eq_ignore_ascii_case(sel))
                    .map(|e| crate::settings::display_title(&e.title))
                    .unwrap_or_else(|| sel.clone());
                left.push(format!("focus: {t} \u{b7} depth {}", self.gx.depth));
            }
            if conn > 0 {
                left.push(format!(
                    "{} connections \u{b7} {} lines drawn",
                    crate::delu_graph::ui::fmt_n(conn),
                    crate::delu_graph::ui::fmt_n(lines)
                ));
            }
        }
        let guard = frame.as_ref().is_some_and(|f| f.guard);
        let mut row = div()
            .h(px(28.))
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
            .children(left.into_iter().map(|s| div().child(s).into_any_element()));
        // never a modal: a failure is one line in the strip (spec 6.5, Error)
        if let Some(e) = st.error.as_deref() {
            row = row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(c(Token::Ink2))
                    .child(e.to_owned()),
            );
        }
        if hidden > 0 {
            row = row
                .child(div().text_color(c(Token::Ink2)).child(if hidden == 1 {
                    format!(
                        "{} hidden",
                        Filter::ALL
                            .iter()
                            .find(|f| self.gx.mask & f.bit() == 0)
                            .map_or("", |f| f.label())
                    )
                } else {
                    format!("{hidden} types hidden")
                }))
                .child(
                    div()
                        .id("st-all")
                        .text_color(c(Token::Ink2))
                        .underline()
                        .cursor_pointer()
                        .child("Show all types")
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.gx.mask = ALL_ON;
                            cx.notify();
                        })),
                );
        }
        if guard {
            row = row
                .child(
                    div()
                        .text_color(c(Token::Ink2))
                        .child("Showing area links only"),
                )
                .child(
                    div()
                        .id("st-show")
                        .text_color(c(Token::Ink2))
                        .underline()
                        .cursor_pointer()
                        .child("Show all")
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.gx.show_all = true;
                            cx.notify();
                        })),
                );
        }
        row.child(div().flex_1())
            .child(div().child("on this device"))
    }

    /// The whole Graph screen, in place of the editor.
    pub(crate) fn gx_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let me = self.reader.path.clone();
        let (props, tens) = self.gx_counts(cx);
        let st = self.graph.read(cx).status();
        let notes = st.notes;
        let ready = notes >= 2;
        let scene = self.gx_scene(cx);
        let top = self.gx_top_bar(props, tens, cx);
        let mode = self.gx.mode;
        let second = match mode {
            // the phone has no chip row: the same chips sit in the filters sheet
            Mode::Graph | Mode::Table if self.gx_touch_phone() => div().into_any_element(),
            Mode::Graph | Mode::Table => self.gx_filter_row(ready, cx).into_any_element(),
            Mode::Tensions | Mode::Proposed => self.gx_view_row(cx).into_any_element(),
        };
        let body: AnyElement = match (mode, scene.clone()) {
            (Mode::Tensions, _) => self.gx_tensions(cx),
            (Mode::Proposed, _) => self.gx_proposed(cx),
            (Mode::Table, Some(s)) => self.gx_table(&s, cx),
            (_, _) if !ready => self.gx_empty(notes, cx),
            // nothing connects: only the empty state, the notes are not drawn as dots
            (_, Some(s)) if s.connected() == 0 => self.gx_empty(notes, cx),
            (_, Some(s)) => {
                let canvas = self.gx_canvas(s.clone(), window, cx);
                let cam = self.gx.cam.get();
                let mut host = canvas
                    .children(self.gx_overlays(&s, cam, cx))
                    .children(self.gx_peek(&s, cx));
                if let Some(n) = self.gx_notice(cx) {
                    host = host.child(n);
                }
                if let Some(o) = self.gx_onboarding(st.notes, cx) {
                    host = host.child(o);
                }
                let side = self
                    .gx
                    .selected
                    .clone()
                    .filter(|p| s.by_path.contains_key(p))
                    // a phone (sheet) and a portrait tablet (drawer) show it only after a pick
                    .filter(|_| !(self.gx_touch_phone() || self.gx_drawer()) || self.gx.picked)
                    .map(|p| self.gx_side(&p, window, cx));
                // the list of loose notes takes the side panel's place
                let side = if self.gx.loose_open {
                    Some(self.gx_loose_panel(&s, cx))
                } else {
                    side
                };
                // the drawer's flat scrim (design/ideas/tablet-portrait-graph.png): one tap closes it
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
        let _ = me;
        let strip = self.gx_status(scene.as_deref(), cx);
        let toast = self.gx_toast(cx);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper))
            .child(top)
            .child(second)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
            .child(strip)
            .children(toast)
            .into_any_element()
    }

    /// The notice strip when earlier-note search is off (spec 6.5).
    fn gx_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.gx.notice_dismissed || self.graph_embedder_on() {
            return None;
        }
        Some(div().absolute().left_0().right_0().top_0().h(px(36.)).flex().items_center().gap(px(12.)).pl(px(20.)).pr(px(10.)).bg(c(Token::Paper2)).border_b_1().border_color(c(Token::Rule)).text_size(px(12.5)).text_color(c(Token::Ink2))
            .child("Similar notes and same questions need earlier-note search (30 MB, on this device).")
            .child(btn("nt-on", "Turn on").h(px(24.)).text_size(px(12.)).on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Library, cx))))
            .child(div().id("nt-x").ml_auto().size(px(24.)).flex().items_center().justify_center().cursor_pointer().child(icon("dl-x", 16., c(Token::Ink3))).on_click(cx.listener(|w, _, _, cx| { w.gx.notice_dismissed = true; cx.notify(); })))
            .into_any_element())
    }

    /// First open with at least 12 notes (spec 6.16). Shown once: dismissing it is kept in the preferences.
    pub(crate) fn gx_onboarding(&self, notes: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.gx.onboarding_dismissed || crate::settings::prefs().graph.onboarded || notes < 12 {
            return None;
        }
        let top = if self.gx.notice_dismissed || self.graph_embedder_on() {
            16.
        } else {
            52.
        };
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
                format!("The graph draws the notes that connect. The other {} are loose. They wait in a row at the bottom instead of floating about, and each one joins in the moment you link it with [[.", fmt_n(rest)),
                "Show loose notes",
            ),
            None => (
                "Your notes, grouped by how they connect".to_owned(),
                "Areas are named after their most connected note, in your words. A dashed line is a relation Delu proposes; it counts only if you confirm it.".to_owned(),
                "Show tensions",
            ),
        };
        let to_loose = loose.is_some();
        Some(
            div()
                .absolute()
                .left(px(20.))
                .top(px(top))
                .w(px(320.))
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
                                .text_size(px(14.5))
                                .line_height(px(20.))
                                .font_weight(FontWeight(650.))
                                .text_color(c(Token::Ink))
                                .child(heading),
                        ),
                )
                .child(
                    div()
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
                            b.on_click(cx.listener(move |w, _, _, cx| {
                                w.gx_dismiss_onboarding(cx);
                                if to_loose {
                                    w.gx_open_loose(cx);
                                } else {
                                    w.gx.mode = Mode::Tensions;
                                }
                                cx.notify();
                            }))
                        })
                        .child(
                            btn_primary("ob-ok", "Got it")
                                .h(px(26.))
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.gx_dismiss_onboarding(cx);
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The first-open card is a one-time coach mark: it stays dismissed across launches.
    fn gx_dismiss_onboarding(&mut self, cx: &mut Context<Self>) {
        self.gx.onboarding_dismissed = true;
        self.set_pref(|p| p.graph.onboarded = true, cx);
    }

    /// 0 or 1 note (spec 6.5).
    fn gx_empty(&self, notes: usize, cx: &mut Context<Self>) -> AnyElement {
        use crate::delu_graph::model::Phase;
        let phase = self.graph.read(cx).status().phase;
        // reading the library for the first time says so, instead of claiming there is nothing
        let reading = matches!(phase, Phase::Loading | Phase::Building { .. }) && notes < 2;
        let (title, line) = if reading {
            (
                "Reading your notes",
                "The graph appears as soon as the first pass ends.".to_string(),
            )
        } else if notes >= 2 {
            (
                "Nothing to draw yet",
                format!(
                    "None of your {} notes connect yet. Link two with [[ and the graph starts there.",
                    fmt_n(notes)
                ),
            )
        } else if notes == 1 {
            (
                "One note so far",
                "Write another and link the two with [[. The graph fills in as you go.".to_string(),
            )
        } else {
            (
                "Nothing to draw yet",
                "Write a few notes and link them with [[. The graph fills in as you go."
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
                "delu-mark",
                c(Token::Paper3),
                c(Token::Ink2),
                title,
                line,
            ))
            .into_any_element()
    }

    pub(crate) fn graph_embedder_on(&self) -> bool {
        self.graph_embedder().is_some()
    }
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
        .w(px(360.))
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

#[allow(dead_code)]
/// The breadcrumb of the touch top bar: "Graph", then the view when it is not the graph itself.
fn crumb_touch(mode: Mode) -> Div {
    let tail = match mode {
        Mode::Tensions => Some("Tensions"),
        Mode::Proposed => Some("Proposed"),
        Mode::Graph | Mode::Table => None,
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(16.))
        .font_weight(FontWeight(650.))
        .child(
            div()
                .text_color(if tail.is_some() {
                    c(Token::Ink3)
                } else {
                    c(Token::Ink)
                })
                .child("Graph"),
        )
        .children(tail.map(|_| icon("dl-chev-r", 16., c(Token::Ink3))))
        .children(tail.map(|t| div().child(t)))
}

fn _unused(_: &str) -> (String, usize) {
    (folder_of(""), short("").len() + theme::MONO_FONT.len())
}
