//! Tensions, the Proposed queue and the Table (spec 6.12, 6.18, 6.19; mockup frames 12, 13, 14, 19).

use delu_graph::{EdgeId, EdgeType, Endpoint, Tension};
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::Mode;
use super::atoms::{btn, btn_primary, c, kbd_s, mono, sample};
use super::compare::Side;
use super::paint::plum;
use super::panel::{ago, gx_reader_line};
use super::scene::{Filter, Scene};
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::icon;

fn serif() -> &'static str {
    "Newsreader"
}

fn well_quote(
    text: &str,
    title: &str,
    date: &str,
    rel: &str,
    id: String,
    cx: &mut Context<Workspace>,
) -> Div {
    let rel = rel.to_owned();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .justify_between()
        .rounded(px(10.))
        .bg(c(Token::Well))
        .p(px(14.))
        .px(px(18.))
        .min_h(px(80.))
        .child(
            div()
                .font_family(serif())
                .text_size(px(18.5))
                .line_height(px(25.))
                .font_weight(FontWeight(if crate::theme::dark() { 370. } else { 400. }))
                .text_color(c(Token::Ink))
                .child(text.to_owned()),
        )
        .child(
            div()
                .mt(px(8.))
                .flex()
                .items_baseline()
                .gap(px(8.))
                .font_family(mono())
                .text_size(px(12.))
                .text_color(c(Token::Ink3))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(if date.is_empty() {
                            title.to_owned()
                        } else {
                            format!("{title} \u{b7} {date}")
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(id))
                        .flex_none()
                        .text_color(c(Token::Ink2))
                        .underline()
                        .cursor_pointer()
                        .child("open")
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.gx_open_note(&rel, window, cx)),
                        ),
                ),
        )
}

/// One compact row of the Table. Evidence is fetched only for the rows the list draws.
#[derive(Debug, Clone)]
pub(crate) struct TableRow {
    pub(crate) id: EdgeId,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) to_path: String,
    pub(crate) ty: EdgeType,
    pub(crate) proposed: bool,
    pub(crate) source: &'static str,
    pub(crate) strength: Option<f32>,
}

const TABLE_WIDTHS: [f32; 5] = [160., 146., 166., 70., 82.];

/// Item 40: on a phone the fixed desktop widths (624 px before Evidence) cut the
/// To column off. From/Relation/To shrink to fit 360 px (each ellipsises) and
/// Source, Strength and Evidence leave the row; the wide table keeps all six.
fn table_widths(compact: bool) -> [f32; 5] {
    if compact {
        [104., 116., 104., 0., 0.]
    } else {
        TABLE_WIDTHS
    }
}

impl Workspace {
    /// A note's date for a well: the same `created` the margin cards show (empty when the note has none).
    pub(super) fn note_date(&self, rel: &str) -> String {
        self.reader
            .bridge
            .as_ref()
            .and_then(|b| b.created_short(rel))
            .unwrap_or_default()
    }

    /// The view row of Tensions and Proposed: scope, sort, move keys (spec 6.12).
    pub(crate) fn gx_view_row(&self, cx: &mut Context<Self>) -> Div {
        let only = self.gx.only_this;
        let one = |label: &'static str, on: bool, v: bool, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("vr-{label}")))
                .when(cfg!(test), |d| {
                    let name = format!("vr-{label}");
                    d.debug_selector(move || name.clone())
                })
                .h(px(22.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .text_size(px(12.))
                .cursor_pointer()
                .font_weight(if on {
                    FontWeight(650.)
                } else {
                    FontWeight(550.)
                })
                .text_color(if on { c(Token::Ink) } else { c(Token::Ink2) })
                .when(on, |d| {
                    d.bg(c(Token::Raised)).shadow(vec![BoxShadow {
                        color: gpui::black().opacity(0.07),
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .child(label)
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.only_this = v;
                    cx.notify();
                }))
        };
        let dd = |label: &str| {
            div()
                .h(px(26.))
                .pl(px(10.))
                .pr(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .border_1()
                .border_color(c(Token::Rule2))
                .text_size(px(12.))
                .font_weight(FontWeight(550.))
                .child(label.to_owned())
                .child(icon("dl-chev-d", 16., c(Token::Ink3)))
        };
        let plain = |s: &str| {
            div()
                .text_size(px(12.))
                .text_color(c(Token::Ink3))
                .child(s.to_owned())
        };
        let mut row = div()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(30.))
            .pr(px(14.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .child(plain("Show"))
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Paper2))
                    .child(one("All notes", !only, false, cx))
                    .child(one("Only this note", only, true, cx)),
            );
        row = if self.gx.mode == Mode::Tensions {
            row.child(div().w(px(10.)))
                .child(plain("Sorted"))
                .child(dd("Most recent first"))
        } else {
            row.child(div().w(px(10.)))
                .child(plain("Relation"))
                .child(dd("All"))
        };
        row.child(div().flex_1()).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(c(Token::Ink3))
                .child(kbd_s("\u{2191}", c(Token::Ink3)))
                .child(kbd_s("\u{2193}", c(Token::Ink3)))
                .child("move"),
        )
    }

    pub(super) fn gx_scope(&self) -> Option<String> {
        if self.gx.only_this {
            self.reader.path.clone()
        } else {
            None
        }
    }

    /// Tensions: pairs of areas, one card per tension (spec 6.12).
    pub(crate) fn gx_tensions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(cmp) = self.gx.compare.clone() {
            return self.gx_compare_view(cmp, cx);
        }
        let scope = self.gx_scope();
        let phone = self.gx_touch_phone();
        let col = self.gx_tensions_body(scope.as_deref(), phone, cx);
        div()
            .id("gx-tensions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.gx.list_scroll)
            .child(col)
            .into_any_element()
    }

    /// "Check the whole library" and what it would cost: nothing is sent before the press.
    /// While it runs, how much is left and Stop. None while nothing would be compared (no AI,
    /// or comparing is off).
    fn gx_check_library(&self, phone: bool, cx: &mut Context<Self>) -> Option<Div> {
        let prefs = crate::settings::prefs();
        if prefs.reader.provider == crate::delu_settings::Provider::NotConnected
            || !crate::delu_ai_rows::comparing_on(&prefs)
        {
            return None;
        }
        let graph = self.graph.read(cx);
        let running = graph.library_pass_running();
        let (pairs, cost) = graph.library_estimate();
        let held = graph.status().held;
        let s = if pairs == 1 { "" } else { "s" };
        let estimate = if running {
            let now = match held {
                "" => "Comparing".to_owned(),
                held => crate::delu_graph::checks::waiting_words(held),
            };
            format!("{now} \u{b7} {pairs} left")
        } else if pairs == 0 {
            "Nothing to compare".to_owned()
        } else if prefs.reader.provider.is_local() {
            format!("About {pairs} comparison{s}, on this computer")
        } else {
            format!("About {pairs} comparison{s}, up to {cost}")
        };
        let (id, label): (&'static str, &'static str) = if running {
            ("gx-pass-stop", "Stop")
        } else {
            ("gx-pass", "Check the whole library")
        };
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(c(Token::Ink3))
                        .child(estimate),
                )
                .child(
                    crate::design::focus::focusable(
                        btn(id, label)
                            .debug_selector(move || id.into())
                            .when(phone, |d| d.h(px(44.))),
                        6.,
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        let asked_by = cx.entity_id();
                        w.graph.update(cx, |g, cx| {
                            if running {
                                g.stop_library_pass(cx);
                            } else {
                                g.start_library_pass(asked_by, cx);
                            }
                        })
                    })),
                ),
        )
    }

    /// The tensions of `scope` as one column for the Graph page, which scrolls it.
    /// (The Connections panel keeps its own tensions group and in-panel compare,
    /// slice B; this body serves the Graph page only.)
    pub(crate) fn gx_tensions_body(
        &mut self,
        scope: Option<&str>,
        phone: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        self.gx.pairs.clear();
        let list = self.gx_tensions_of(scope, cx);
        let area_labels: std::collections::HashMap<u32, String> = self
            .gx
            .scene
            .as_ref()
            .map(|s| s.areas.iter().map(|a| (a.id, a.label.clone())).collect())
            .unwrap_or_default();
        let groups = group_tensions(&list, &|id| area_labels.get(&id).cloned());
        let total: usize = groups.iter().map(|g| g.items.len()).sum();
        let mut col = div()
            .flex()
            .flex_col()
            .px(px(if phone { 20. } else { 40. }))
            .pt(px(26.))
            .pb(px(30.))
            .gap(px(6.));
        // The count under the intro: the chip and the top bar read the same passage-backed list.
        // Beside it, the one press that compares the whole library (ai-connections §10.2),
        // there while Delu compares at all.
        let count = (total > 0).then(|| {
            let all = self.gx_tensions_of(None, cx).len();
            div()
                .font_family(mono())
                .text_size(px(11.5))
                .text_color(c(Token::Ink3))
                .child(tension_line(total, groups.len(), all))
        });
        let check = self.gx_check_library(phone, cx);
        if count.is_some() || check.is_some() {
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(div().children(count))
                    .children(check),
            );
        }
        if total == 0 {
            // a graph still being read has not looked yet: say so instead of claiming there are none
            let reading = !matches!(
                self.graph.read(cx).status().phase,
                crate::delu_graph::model::Phase::Ready
            );
            let (title, line) = if reading {
                ("Reading your notes\u{2026}", String::new())
            } else {
                // cut to one note: say what the rest of the library has
                let all = self.gx_tensions_of(None, cx).len();
                if all > 0 {
                    (
                        "No tensions here",
                        format!("0 tensions in this note (of {all} in all notes)."),
                    )
                } else {
                    (
                        "No tensions here",
                        "Delu looks for them while you write.".to_owned(),
                    )
                }
            };
            col = col.child(div().flex().justify_center().pt(px(48.)).child(
                super::graph_view::gx_notice_block("dl-ne", plum().tint, plum().ink, title, line),
            ));
        }
        let mut idx = 0;
        for group in groups {
            let head = group.head.clone();
            col = col.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(14.))
                    .items_start()
                    .mt(px(10.))
                    .child(
                        div()
                            .size(px(30.))
                            .mt(px(2.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(plum().tint)
                            .child(icon("dl-ne", 18., plum().ink)),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .w_full()
                                    .when(!phone, |d| {
                                        d.overflow_hidden().whitespace_nowrap().text_ellipsis()
                                    })
                                    .text_size(px(if phone { 17. } else { 19. }))
                                    .line_height(px(if phone { 22. } else { 23. }))
                                    .font_weight(FontWeight(650.))
                                    .child(head),
                            )
                            .children(tension_on_line(&group.keywords).map(|line| {
                                div()
                                    .font_family(mono())
                                    .text_size(px(13.))
                                    .text_color(c(Token::Ink3))
                                    .mb(px(4.))
                                    .child(line)
                            })),
                    ),
            );
            for t in group.items {
                let focus = idx == self.gx.card;
                let e = t.edge.clone();
                let find = |k: &delu_graph::Endpoint| {
                    k.note().map(|n| n.as_str().to_owned()).unwrap_or_default()
                };
                let (fa, fb) = (find(&e.from), find(&e.to));
                let title = |k: &delu_graph::Endpoint| match k {
                    delu_graph::Endpoint::Note { title, .. } => title.clone(),
                    _ => String::new(),
                };
                let q = |p: &str| {
                    e.quotes
                        .iter()
                        .find(|q| q.note.as_str() == p)
                        .map(|q| q.exact.clone())
                        .unwrap_or_default()
                };
                let reason = e.reason.clone();
                let id2 = e.id.clone();
                let pinned = self.gx.pinned.contains(&e.id);
                let (pin_id, from_id) = (e.id.clone(), fa.clone());
                let pin_toggle_id = pin_id.clone();
                let (side_a, side_b) = (
                    Side {
                        rel: fa.clone(),
                        title: title(&e.from),
                        quote: q(&fa),
                    },
                    Side {
                        rel: fb.clone(),
                        title: title(&e.to),
                        quote: q(&fb),
                    },
                );
                self.gx.pairs.push((side_a.clone(), side_b.clone()));
                col = col.child(
                    div()
                        .id(SharedString::from(format!("tn-{idx}")))
                        .debug_selector(move || format!("gx-tension-card-{idx}"))
                        .ml(px(if phone { 0. } else { 32. }))
                        .when(!phone, |d| d.max_w(px(960.)))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(10.))
                        .rounded(px(14.))
                        .mb(px(8.))
                        .border_2()
                        .border_color(if focus {
                            c(Token::Focus)
                        } else {
                            gpui::transparent_black()
                        })
                        .when(pinned, |d| d.child(icon("pin", 12., c(Token::Ink3))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .when(phone, |d| d.flex_col().items_stretch())
                                .child(well_quote(
                                    &q(&fa),
                                    &title(&e.from),
                                    &self.note_date(&fa),
                                    &fa,
                                    format!("tn-o1-{idx}"),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .w(px(70.))
                                        .when(phone, |d| d.h(px(16.)).w_full())
                                        .flex_none()
                                        .flex()
                                        .justify_center()
                                        .text_size(px(24.))
                                        .text_color(c(Token::Ink2))
                                        .child("\u{2260}"),
                                )
                                .child(well_quote(
                                    &q(&fb),
                                    &title(&e.to),
                                    &self.note_date(&fb),
                                    &fb,
                                    format!("tn-o2-{idx}"),
                                    cx,
                                )),
                        )
                        .children(reason.map(|r| {
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(10.))
                                .text_size(px(13.5))
                                .text_color(c(Token::Ink2))
                                .child(icon("delu-mark", 16., c(Token::Ink3)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(move || format!("gx-tension-why-{idx}"))
                                        .child(r),
                                )
                                .child(
                                    div()
                                        .font_family(mono())
                                        .text_size(px(12.))
                                        .flex_none()
                                        .text_color(c(Token::Ink3))
                                        .child(format!("Delu \u{b7} noticed {}", ago(e.at))),
                                )
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(
                                    btn_primary(
                                        SharedString::from(format!("tn-both-{idx}")),
                                        "Open both",
                                    )
                                    .h(px(if phone { 44. } else { 28. }))
                                    .children((!phone).then(|| kbd_s("\u{21b5}", c(Token::Paper3))))
                                    .on_click(cx.listener(
                                        move |w, _, _, cx| {
                                            w.gx_compare(side_a.clone(), side_b.clone(), cx)
                                        },
                                    )),
                                )
                                .child(
                                    btn(SharedString::from(format!("tn-conf-{idx}")), "Confirm")
                                        .h(px(if phone { 44. } else { 28. }))
                                        .children((!phone).then(|| kbd_s("A", c(Token::Ink3))))
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            w.gx_confirm_id(&pin_id, Some(&from_id), window, cx)
                                        })),
                                )
                                .child(
                                    btn(
                                        SharedString::from(format!("tn-dis-{idx}")),
                                        if phone { "Dismiss" } else { "Dismiss tension" },
                                    )
                                    .h(px(if phone { 44. } else { 28. }))
                                    .children((!phone).then(|| kbd_s("D", c(Token::Ink3))))
                                    .when(cfg!(test), |d| {
                                        let name = format!("tn-dis-{idx}");
                                        d.debug_selector(move || name.clone())
                                    })
                                    .on_click(cx.listener(
                                        move |w, _, window, cx| w.gx_dismiss(&id2, window, cx),
                                    )),
                                )
                                .child(
                                    btn(SharedString::from(format!("tn-pin-{idx}")), "Pin")
                                        .h(px(if phone { 44. } else { 28. }))
                                        .children((!phone).then(|| kbd_s("P", c(Token::Ink3))))
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            if !w.gx.pinned.remove(&pin_toggle_id) {
                                                w.gx.pinned.insert(pin_toggle_id.clone());
                                            }
                                            cx.notify();
                                        })),
                                ),
                        ),
                );
                idx += 1;
            }
        }
        col
    }

    /// The Proposed queue (spec 6.19).
    pub(crate) fn gx_proposed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(cmp) = self.gx.compare.clone() {
            return self.gx_compare_view(cmp, cx);
        }
        self.gx.pairs.clear();
        let scope = self.gx_scope();
        let list = self.graph.read(cx).proposals(scope.as_deref());
        let phone = self.gx_touch_phone();
        let mut col = div()
            .flex()
            .flex_col()
            .px(px(40.))
            .pt(px(26.))
            .pb(px(30.))
            .gap(px(6.));
        col = col.child(div().text_size(px(28.)).font_weight(FontWeight(750.)).line_height(px(31.)).text_color(c(Token::Ink)).child("Proposed"))
            .child(div().max_w(px(560.)).mb(px(14.)).text_size(px(14.5)).line_height(px(21.)).text_color(c(Token::Ink2)).child("Relations Delu suggests between your notes. Confirming saves the link in the note it belongs to."));
        if list.is_empty() {
            let prefs = crate::settings::prefs();
            let why = if prefs.reader.provider == crate::delu_settings::Provider::NotConnected {
                crate::delu_reader::state::say::CONNECT_IN_SETTINGS
            } else {
                crate::delu_ai_rows::comparing_off_words(&prefs)
                    .unwrap_or("Nothing proposed. Delu compares similar notes while you write.")
            };
            col = col.child(
                div()
                    .text_size(px(14.))
                    .text_color(c(Token::Ink2))
                    .child(why),
            );
        }
        let order = [
            (
                vec![EdgeType::Supports, EdgeType::ExpandsOn],
                "Backs up \u{b7} Expands on",
            ),
            (vec![EdgeType::PullsAgainst], "Pulls against"),
            (vec![EdgeType::SameQuestion], "Same question"),
        ];
        let mut idx = 0;
        for (tys, head) in order {
            let items: Vec<_> = list
                .iter()
                .filter(|p| tys.contains(&p.ty))
                .cloned()
                .collect();
            if items.is_empty() {
                continue;
            }
            col = col.child(
                div()
                    .mt(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(sample(Filter::of(tys[0]), true, 28., c(Token::Paper)))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight(650.))
                            .child(head),
                    )
                    .child(
                        div()
                            .font_family(mono())
                            .text_size(px(12.))
                            .text_color(c(Token::Ink3))
                            .child(items.len().to_string()),
                    ),
            );
            for p in items {
                let focus = idx == self.gx.card;
                let (e1, e2) = (p.clone(), p.edge.clone());
                let (l, r) = (p.left.as_str().to_owned(), p.right.as_str().to_owned());
                let (side_l, side_r) = (
                    Side {
                        rel: l.clone(),
                        title: p.left_title.clone(),
                        quote: p.left_quote.clone(),
                    },
                    Side {
                        rel: r.clone(),
                        title: p.right_title.clone(),
                        quote: p.right_quote.clone(),
                    },
                );
                self.gx.pairs.push((side_l.clone(), side_r.clone()));
                let whose = if p.will_write.0 == p.left {
                    "the left note"
                } else {
                    "the right note"
                };
                let mid = if p.ty.is_directed() {
                    "\u{2192}"
                } else {
                    "\u{2260}"
                };
                let rel_line = if p.ty.is_directed() {
                    format!(
                        "both passages found word for word \u{b7} left {} right",
                        p.label
                    )
                } else {
                    "both passages found word for word".to_owned()
                };
                col = col.child(
                    div()
                        .id(SharedString::from(format!("pq-{idx}")))
                        .max_w(px(960.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(10.))
                        .rounded(px(14.))
                        .mb(px(8.))
                        .border_1()
                        .border_color(c(Token::Ink4))
                        .border_dashed()
                        .when(focus, |d| d.border_2().border_color(c(Token::Focus)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .when(phone, |d| d.flex_col().items_stretch())
                                .child(well_quote(
                                    &p.left_quote,
                                    &p.left_title,
                                    &self.note_date(&l),
                                    &l,
                                    format!("pq-o1-{idx}"),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .w(px(70.))
                                        .when(phone, |d| d.h(px(16.)).w_full())
                                        .flex_none()
                                        .flex()
                                        .justify_center()
                                        .text_size(px(24.))
                                        .text_color(c(Token::Ink3))
                                        .child(mid),
                                )
                                .child(well_quote(
                                    &p.right_quote,
                                    &p.right_title,
                                    &self.note_date(&r),
                                    &r,
                                    format!("pq-o2-{idx}"),
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .font_family(mono())
                                .text_size(px(12.))
                                .text_color(c(Token::Ink3))
                                .child(icon("dl-check", 12., c(Token::Ink3)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(rel_line),
                                ),
                        )
                        .child(gx_reader_line(
                            p.reason.clone(),
                            "Delu \u{b7} shown here only",
                            format!("gx-proposal-card-{idx}"),
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    btn_primary(
                                        SharedString::from(format!("pq-ok-{idx}")),
                                        "Confirm",
                                    )
                                    .child(kbd_s("A", c(Token::Paper3)))
                                    .on_click(cx.listener(
                                        move |w, _, window, cx| w.gx_confirm(&e1, None, window, cx),
                                    )),
                                )
                                .child(
                                    btn(SharedString::from(format!("pq-no-{idx}")), "Not related")
                                        .child(kbd_s("D", c(Token::Ink3)))
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            w.gx_dismiss(&e2, window, cx)
                                        })),
                                )
                                .child(
                                    btn(SharedString::from(format!("pq-open-{idx}")), "Open both")
                                        .child(kbd_s("\u{21b5}", c(Token::Ink3)))
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            w.gx_compare(side_l.clone(), side_r.clone(), cx)
                                        })),
                                )
                                .child(
                                    div()
                                        .ml(px(8.))
                                        .font_family(mono())
                                        .text_size(px(12.))
                                        .text_color(c(Token::Ink3))
                                        .child(format!("Saves this link in {whose}")),
                                ),
                        ),
                );
                idx += 1;
            }
        }
        div()
            .id("gx-proposed")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.gx.list_scroll)
            .child(col)
            .into_any_element()
    }

    /// The Table view: one compact row per relation, virtualised, with a focused row and a footer.
    pub(crate) fn gx_table(
        &mut self,
        scene: &Scene,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.gx_table_rows(scene, cx);
        let n = rows.len();
        self.gx.table_row = self.gx.table_row.min(n.saturating_sub(1));
        let list = uniform_list(
            "gx-table-list",
            n,
            cx.processor({
                let rows = rows.clone();
                move |w, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| w.gx_table_line(&rows, i, cx))
                        .collect::<Vec<_>>()
                }
            }),
        )
        .track_scroll(&self.gx.table_scroll)
        .flex_1()
        .min_h_0();
        let compact = self.gx_touch_phone();
        let widths = table_widths(compact);
        let head = |i: usize, label: &'static str, cx: &mut Context<Self>| {
            let on = i == self.gx.sort.0;
            let d = div()
                .id(SharedString::from(format!("th-{i}")))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(12.5))
                .font_weight(FontWeight(600.))
                .text_color(c(Token::Ink3))
                .cursor_pointer();
            let d = if i < 5 {
                d.w(px(widths[i]))
            } else {
                d.flex_1()
            };
            d.child(label)
                .when(on, |d| d.child(icon("dl-sort", 12., c(Token::Ink2))))
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.sort = (
                        i,
                        if w.gx.sort.0 == i {
                            !w.gx.sort.1
                        } else {
                            false
                        },
                    );
                    cx.notify();
                }))
        };
        let header = div()
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(20.))
            .pr(px(14.))
            .border_b_1()
            .border_color(c(Token::Rule))
            .bg(c(Token::Paper2))
            .child(head(0, "From", cx))
            .child(head(1, "Relation", cx))
            .child(head(2, "To", cx))
            .when(!compact, |d| d.child(head(3, "Source", cx)))
            .when(!compact, |d| d.child(head(4, "Strength", cx)))
            .when(!compact, |d| d.child(head(5, "Evidence", cx)));
        let (top, bottom) = {
            let b = self.gx.table_scroll.0.borrow();
            let base = &b.base_handle;
            let at = -f32::from(base.offset().y);
            let height = f32::from(window.viewport_size().height)
                - 44.
                - 28.
                - super::page::chips_h(self.gx_touch())
                - 26.
                - 28.;
            (
                (at / 28.).floor() as usize,
                ((at + height) / 28.).ceil() as usize,
            )
        };
        let sort_label = ["From", "Relation", "To", "Source", "Strength"][self.gx.sort.0.min(4)];
        let keys = table_key_hints(!self.gx_touch());
        let foot = div()
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(20.))
            .pr(px(14.))
            .border_t_1()
            .border_color(c(Token::Rule))
            .font_family(mono())
            .text_size(px(11.))
            .text_color(c(Token::Ink3))
            .debug_selector(|| "gx-table-foot".into())
            .child(if compact {
                table_foot_line_phone(n, top.min(n), bottom.min(n))
            } else {
                table_foot_line(n, top.min(n), bottom.min(n), sort_label)
            })
            .child(div().flex_1())
            .when(keys, |d| {
                d.child(format!(
                    "\u{2191}\u{2193} \u{b7} \u{21b5} open \u{b7} {}",
                    crate::shortcuts::keys("\u{2318}\u{21b5}")
                ))
            });
        div()
            .id("gx-table")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .child(foot)
            .into_any_element()
    }

    /// One visible Table row. Only here is a Similar edge asked for its evidence.
    fn gx_table_line(&self, rows: &[TableRow], i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = rows.get(i) else {
            return div().h(px(28.)).into_any_element();
        };
        let focus = i == self.gx.table_row;
        let f = Filter::of(r.ty);
        let label = if r.proposed {
            format!("{} \u{b7} proposed", r.ty.label())
        } else {
            r.ty.label().to_owned()
        };
        let evidence = self
            .gx_why(&r.id, cx)
            .first()
            .map_or_else(|| "None".to_owned(), |q| q.exact.clone());
        let compact = self.gx_touch_phone();
        let widths = table_widths(compact);
        let mut row = div()
            .id(SharedString::from(format!("tr-{i}")))
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(18.))
            .pr(px(14.))
            .border_l_2()
            .border_color(if focus {
                c(Token::Ink)
            } else {
                gpui::transparent_black()
            })
            .border_b_1()
            .border_color(c(Token::Rule))
            .when(focus, |d| d.bg(c(Token::Paper3)))
            .text_size(px(13.))
            .on_click(cx.listener(move |w, _, _, cx| {
                w.gx.table_row = i;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(widths[0]))
                    .pr(px(8.))
                    .flex_none()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight(600.))
                    .child(r.from.clone()),
            )
            .child(
                div()
                    .w(px(widths[1]))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(sample(f, r.proposed, 28., c(Token::Paper)))
                    .child(label),
            )
            .child(
                div()
                    .w(px(widths[2]))
                    .pr(px(8.))
                    .flex_none()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight(600.))
                    .child(r.to.clone()),
            );
        if !compact {
            row = row
                .child(
                    div()
                        .w(px(widths[3]))
                        .flex_none()
                        .font_family(mono())
                        .text_size(px(11.5))
                        .text_color(c(Token::Ink3))
                        .child(r.source),
                )
                .child(
                    div()
                        .w(px(widths[4]))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .font_family(mono())
                        .text_size(px(11.5))
                        .text_color(c(Token::Ink3))
                        .child(match r.strength {
                            Some(s) => div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .w(px(40.))
                                        .h(px(3.))
                                        .rounded(px(2.))
                                        .bg(c(Token::Rule))
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(s.clamp(0., 1.)))
                                                .rounded(px(2.))
                                                .bg(c(Token::Ink3)),
                                        ),
                                )
                                .child(format!("{s:.2}"))
                                .into_any_element(),
                            None => div().child("\u{2013}").into_any_element(),
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(serif())
                        .text_size(px(15.))
                        .text_color(c(Token::Ink))
                        .child(evidence),
                );
        }
        row.into_any_element()
    }
}

/// One area pair (or one note pair) and the tensions under it.
#[derive(Debug, Clone)]
pub(crate) struct TensionGroup {
    /// The two area names, or the two note titles when an area is missing or shared.
    pub(crate) head: String,
    /// Content words both passages use, from the group's first tension.
    pub(crate) keywords: Vec<String>,
    /// The cards under this head.
    pub(crate) items: Vec<Tension>,
}

/// The mono line only names a subject when there are at least two shared content words.
fn tension_on_line(keywords: &[String]) -> Option<String> {
    (keywords.len() >= 2).then(|| format!("on: {}", keywords.join(" \u{b7} ")))
}

/// Groups tensions by their two areas, falling back to the note-title pair. No GPUI here.
fn group_tensions(
    list: &[Tension],
    area_label: &dyn Fn(u32) -> Option<String>,
) -> Vec<TensionGroup> {
    let title = |ep: &Endpoint| match ep {
        Endpoint::Note { title, .. } => title.clone(),
        _ => String::new(),
    };
    let note = |ep: &Endpoint| {
        ep.note()
            .map_or_else(String::new, |k| k.as_str().to_owned())
    };
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut groups: Vec<(String, TensionGroup)> = Vec::new();
    for t in list {
        let areas = t.areas.map(|(a, b)| (a.0, b.0));
        let (key, head) = match areas {
            Some((a, b)) if a != b => {
                let names = area_label(a).zip(area_label(b));
                let pair = if a < b { (a, b) } else { (b, a) };
                match names {
                    Some((x, y)) if !x.is_empty() && !y.is_empty() && a != b => (
                        format!("area:{}:{}", pair.0, pair.1),
                        format!("{x} \u{2260} {y}"),
                    ),
                    _ => {
                        let (x, y) = (title(&t.edge.from), title(&t.edge.to));
                        (
                            format!("note:{}:{}", pair.0, pair.1),
                            format!("{x} \u{2260} {y}"),
                        )
                    }
                }
            }
            _ => {
                let (a, b) = (note(&t.edge.from), note(&t.edge.to));
                let pair = if a < b { (&a, &b) } else { (&b, &a) };
                (
                    format!("note:{}:{}", pair.0, pair.1),
                    format!("{} \u{2260} {}", title(&t.edge.from), title(&t.edge.to)),
                )
            }
        };
        if let Some(&i) = at.get(&key) {
            groups[i].1.items.push(t.clone());
        } else {
            at.insert(key.clone(), groups.len());
            groups.push((
                key,
                TensionGroup {
                    head,
                    keywords: t.keywords.clone(),
                    items: vec![t.clone()],
                },
            ));
        }
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

/// The Table's left footer line: totals, sort and the rows on screen.
fn table_foot_line(rows: usize, top: usize, bottom: usize, sort: &str) -> String {
    format!(
        "{} connections \u{b7} sorted by {sort} \u{b7} {}\u{2013}{} of {} in view",
        super::fmt_n(rows),
        super::fmt_n(top),
        super::fmt_n(bottom),
        super::fmt_n(rows)
    )
}

/// The phone Table's one status line (item 3 round 3): totals and the rows on
/// screen only, short enough to fit a 360 px phone whole; the sort stands in
/// the header's arrow. The graph strip below the table is suppressed on a
/// phone in Table mode, so this line is the only one.
fn table_foot_line_phone(rows: usize, top: usize, bottom: usize) -> String {
    format!(
        "{} connections \u{b7} {}\u{2013}{} of {}",
        super::fmt_n(rows),
        super::fmt_n(top),
        super::fmt_n(bottom),
        super::fmt_n(rows)
    )
}

/// Key caps are for a keyboard; touch draws the footer without them.
fn table_key_hints(keyboard: bool) -> bool {
    keyboard
}

/// The strip's count of tensions: "7 tensions in 3 pairs of areas", and when the list is cut to one note, how many
/// the library has, so the page never seems to disagree with the chip in the top bar.
fn tension_line(shown: usize, pairs: usize, all: usize) -> String {
    let noun = if shown == 1 { "tension" } else { "tensions" };
    let of = if shown == all {
        String::new()
    } else {
        format!(" (of {all} in all notes)")
    };
    let pair = if pairs == 1 { "pair" } else { "pairs" };
    format!("{shown} {noun}{of} in {pairs} {pair} of areas")
}

#[cfg(test)]
mod tension_line_tests {
    use super::tension_line;

    /// QA 31: the Tensions page said 1 while the Table header said 7.
    #[test]
    fn a_page_cut_to_one_note_says_how_many_the_library_has() {
        assert_eq!(tension_line(7, 3, 7), "7 tensions in 3 pairs of areas");
        assert_eq!(
            tension_line(1, 1, 7),
            "1 tension (of 7 in all notes) in 1 pair of areas"
        );
    }
}

#[cfg(test)]
mod group_tensions_tests {
    use super::{group_tensions, tension_on_line};
    use delu_graph::{AreaId, EdgeId, EdgeType, Endpoint, NoteKey, Origin, Status, Tension};

    fn one(a: &str, b: &str, areas: Option<(u32, u32)>, kws: &[&str]) -> Tension {
        let note = |path: &str| Endpoint::Note {
            path: NoteKey::new(path).unwrap(),
            title: path.trim_end_matches(".md").to_owned(),
        };
        Tension {
            edge: delu_graph::EdgeView {
                id: EdgeId::derive(EdgeType::PullsAgainst, a, b, ""),
                ty: EdgeType::PullsAgainst,
                label: "pulls against".into(),
                from: note(a),
                to: note(b),
                origin: Origin::Authored,
                status: Status::Live,
                weight: 1.,
                quotes: Vec::new(),
                reason: None,
                model: None,
                at: 0,
                key: None,
            },
            areas: areas.map(|(x, y)| (AreaId(x), AreaId(y))),
            keywords: kws.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn one_area_pair_groups_two_note_pairs() {
        let list = vec![
            one("a.md", "b.md", Some((1, 2)), &["rents", "parking"]),
            one("c.md", "d.md", Some((2, 1)), &["rents", "parking"]),
        ];
        let groups = group_tensions(&list, &|id| {
            Some(match id {
                1 => "Essays".into(),
                2 => "Ines".into(),
                _ => String::new(),
            })
        });
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].head, "Essays \u{2260} Ines");
        assert_eq!(groups[0].items.len(), 2);
    }

    #[test]
    fn a_named_area_head_falls_back_to_note_titles() {
        let list = vec![one("a.md", "b.md", None, &["rents"])];
        let groups = group_tensions(&list, &|id| Some(format!("area {id}")));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].head, "a \u{2260} b");
    }

    #[test]
    fn no_on_line_with_one_keyword() {
        assert_eq!(tension_on_line(&["rents".into()]), None);
        assert_eq!(
            tension_on_line(&["parking".into(), "rents".into()]).as_deref(),
            Some("on: parking \u{b7} rents")
        );
    }
}

#[cfg(test)]
mod table_foot_tests {
    use super::{table_foot_line, table_foot_line_phone};

    /// Item 3 (round 3): the phone line drops the sort and "in view" so it fits
    /// a 360 px phone whole.
    #[test]
    fn the_phone_foot_line_is_short() {
        assert_eq!(
            table_foot_line_phone(7, 0, 7),
            "7 connections \u{b7} 0\u{2013}7 of 7"
        );
        assert!(
            table_foot_line_phone(1236, 23, 45).chars().count() <= 34,
            "fits 360px at 11px mono: {}",
            table_foot_line_phone(1236, 23, 45)
        );
    }

    #[test]
    fn the_foot_line_reads_as_the_design() {
        assert_eq!(
            table_foot_line(1236, 23, 45, "Relation"),
            "1,236 connections \u{b7} sorted by Relation \u{b7} 23\u{2013}45 of 1,236 in view"
        );
    }

    #[test]
    fn a_touch_table_hides_the_key_hints() {
        assert!(!super::table_key_hints(false));
        assert!(super::table_key_hints(true));
    }

    /// Item 40: the compact widths fit a 360 px phone with the row's padding
    /// (18 + 14), so From/Relation/To all show; the wide table keeps its widths.
    #[test]
    fn compact_table_columns_fit_a_phone() {
        let w = super::table_widths(true);
        assert!(w[0] + w[1] + w[2] + 32. <= 360., "{w:?}");
        assert_eq!(super::table_widths(false), super::TABLE_WIDTHS);
    }
}
