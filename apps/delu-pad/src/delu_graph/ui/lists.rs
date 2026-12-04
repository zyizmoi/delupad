//! Tensions, the Proposed queue and the Table (spec 6.12, 6.18, 6.19; mockup frames 12, 13, 14, 19).

use delu_graph::{EdgeType, Tension};
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::Mode;
use super::atoms::{btn, btn_primary, c, kbd_s, mono, sample};
use super::compare::Side;
use super::graph_view::fmt_n;
use super::paint::plum;
use super::panel::ago;
use super::scene::{Filter, Scene, rank};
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
        self.gx.pairs.clear();
        let scope = self.gx_scope();
        let list = self.gx_tensions_of(scope.as_deref(), cx);
        #[allow(clippy::type_complexity, reason = "a local grouping tuple, used once")]
        let mut groups: Vec<(String, Vec<String>, Option<String>, Vec<Tension>)> = Vec::new();
        for t in list.iter().cloned() {
            let title = |e: &delu_graph::Endpoint| match e {
                delu_graph::Endpoint::Note { title, .. } => title.clone(),
                _ => String::new(),
            };
            // The head is the two notes the quotes come from; the areas, when they differ, are a small line under it.
            let head = format!("{} \u{2260} {}", title(&t.edge.from), title(&t.edge.to));
            // the folders of the two notes when they differ, muted: never the notes' names again
            let folder = |e: &delu_graph::Endpoint| {
                e.note()
                    .map(|n| n.as_str())
                    .and_then(|rel| rel.rsplit_once('/'))
                    .and_then(|(dir, _)| dir.rsplit('/').next())
                    .filter(|d| !d.is_empty())
                    .map(str::to_owned)
            };
            let area_line = match (folder(&t.edge.from), folder(&t.edge.to)) {
                (Some(a), Some(b)) if a != b => Some(format!("{a} \u{2260} {b}")),
                _ => None,
            };
            match groups.iter_mut().find(|g| g.0 == head) {
                Some(g) => g.3.push(t),
                None => groups.push((head, t.keywords.clone(), area_line, vec![t])),
            }
        }
        let total: usize = groups.iter().map(|g| g.3.len()).sum();
        let mut col = div()
            .flex()
            .flex_col()
            .px(px(40.))
            .pt(px(26.))
            .pb(px(30.))
            .gap(px(6.));
        col = col.child(div().text_size(px(28.)).font_weight(FontWeight(750.)).line_height(px(31.)).text_color(c(Token::Ink)).child("Tensions"))
            .child(div().max_w(px(560.)).mb(px(14.)).text_size(px(14.5)).line_height(px(21.)).text_color(c(Token::Ink2)).child("Pairs of your own passages that can\u{2019}t both be true. Delu found them while you wrote. Nothing here is rewritten or summarised."));
        // The count under the intro: cut to the open note, it says how many the library has (the chip agrees).
        if total > 0 {
            let all = self.gx_tensions_of(None, cx).len();
            let pairs = {
                let mut s: Vec<_> = list.iter().map(|t| t.areas).collect();
                s.dedup();
                s.len().max(1)
            };
            col = col.child(
                div()
                    .font_family(mono())
                    .text_size(px(11.5))
                    .text_color(c(Token::Ink3))
                    .child(tension_line(total, pairs, all)),
            );
        }
        if total == 0 {
            // a graph still being read has not looked yet: say so instead of claiming there are none
            let reading = !matches!(
                self.graph.read(cx).status().phase,
                crate::delu_graph::model::Phase::Ready
            );
            let (title, line) = if reading {
                (
                    "Reading your notes",
                    "Tensions appear as soon as the first pass ends.".to_owned(),
                )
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
                        "No tensions found",
                        "Delu looks for them while you write.".to_owned(),
                    )
                }
            };
            col = col.child(div().flex().justify_center().pt(px(48.)).child(
                super::graph_view::gx_notice_block("dl-ne", plum().tint, plum().ink, title, line),
            ));
        }
        let mut idx = 0;
        for (head, kws, area_line, items) in groups {
            col = col.child(
                div()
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
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_weight(FontWeight(650.))
                                    .child(head),
                            )
                            .child(
                                div()
                                    .font_family(mono())
                                    .text_size(px(13.))
                                    .text_color(c(Token::Ink3))
                                    .mb(px(4.))
                                    .child(match &area_line {
                                        Some(a) => {
                                            format!("{a} \u{b7} on: {}", kws.join(" \u{b7} "))
                                        }
                                        None => format!("on: {}", kws.join(" \u{b7} ")),
                                    }),
                            ),
                    ),
            );
            for t in items {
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
                        .ml(px(32.))
                        .max_w(px(960.))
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
                        .child(
                            div()
                                .flex()
                                .items_center()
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
                                .text_size(px(16.))
                                .text_color(c(Token::Ink2))
                                .child(icon("delu-mark", 16., c(Token::Ink3)))
                                .child(r)
                                .child(
                                    div()
                                        .font_family(mono())
                                        .text_size(px(12.))
                                        .text_color(c(Token::Ink3))
                                        .child(format!("Delu \u{b7} noticed {}", ago(e.at))),
                                )
                        }))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    btn_primary(
                                        SharedString::from(format!("tn-both-{idx}")),
                                        "Open both side by side",
                                    )
                                    .child(kbd_s("\u{21b5}", c(Token::Paper3)))
                                    .on_click(cx.listener(
                                        move |w, _, _, cx| {
                                            w.gx_compare(side_a.clone(), side_b.clone(), cx)
                                        },
                                    )),
                                )
                                .child(
                                    btn(SharedString::from(format!("tn-conf-{idx}")), "Confirm")
                                        .child(kbd_s("A", c(Token::Ink3))),
                                )
                                .child(
                                    btn(
                                        SharedString::from(format!("tn-dis-{idx}")),
                                        "Dismiss tension",
                                    )
                                    .child(kbd_s("D", c(Token::Ink3)))
                                    .on_click(
                                        cx.listener(move |w, _, _, cx| w.gx_dismiss(&id2, cx)),
                                    ),
                                )
                                .child(
                                    btn(SharedString::from(format!("tn-pin-{idx}")), "Pin")
                                        .child(kbd_s("P", c(Token::Ink3))),
                                ),
                        ),
                );
                idx += 1;
            }
        }
        div()
            .id("gx-tensions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.gx.list_scroll)
            .child(col)
            .into_any_element()
    }

    /// The Proposed queue (spec 6.19).
    pub(crate) fn gx_proposed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(cmp) = self.gx.compare.clone() {
            return self.gx_compare_view(cmp, cx);
        }
        self.gx.pairs.clear();
        let scope = self.gx_scope();
        let list = self.graph.read(cx).proposals(scope.as_deref());
        let mut col = div()
            .flex()
            .flex_col()
            .px(px(40.))
            .pt(px(26.))
            .pb(px(30.))
            .gap(px(6.));
        col = col.child(div().text_size(px(28.)).font_weight(FontWeight(750.)).line_height(px(31.)).text_color(c(Token::Ink)).child("Proposed"))
            .child(div().max_w(px(560.)).mb(px(14.)).text_size(px(14.5)).line_height(px(21.)).text_color(c(Token::Ink2)).child("Relations Delu suggests between your notes. They count only if you confirm them. Confirming adds one key to a note\u{2019}s frontmatter."));
        if list.is_empty() {
            let on = crate::settings::prefs().graph.ai_relations;
            col = col.child(
                div()
                    .text_size(px(14.))
                    .text_color(c(Token::Ink2))
                    .child(if on {
                        "Nothing proposed. Relation checks run while you write."
                    } else {
                        "Turn on Find relations with your model in Settings."
                    }),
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
                let key = p.will_write.1;
                let whose = if p.will_write.0 == p.left {
                    "the left note's"
                } else {
                    "the right note's"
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
                        .border_2()
                        .border_color(if focus {
                            c(Token::Focus)
                        } else {
                            gpui::transparent_black()
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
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
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .font_family(mono())
                                .text_size(px(12.))
                                .text_color(c(Token::Ink3))
                                .child(icon("dl-check", 12., c(Token::Ink3)))
                                .child(rel_line),
                        )
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(10.))
                                .text_size(px(16.))
                                .text_color(c(Token::Ink2))
                                .child(icon("delu-mark", 16., c(Token::Ink3)))
                                .child(p.reason.clone())
                                .child(
                                    div()
                                        .font_family(mono())
                                        .text_size(px(12.))
                                        .text_color(c(Token::Ink3))
                                        .child("Delu \u{b7} shown here only"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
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
                                        .on_click(
                                            cx.listener(move |w, _, _, cx| w.gx_dismiss(&e2, cx)),
                                        ),
                                )
                                .child(
                                    btn(
                                        SharedString::from(format!("pq-open-{idx}")),
                                        "Open both side by side",
                                    )
                                    .child(kbd_s("\u{21b5}", c(Token::Ink3)))
                                    .on_click(cx.listener(
                                        move |w, _, _, cx| {
                                            w.gx_compare(side_l.clone(), side_r.clone(), cx)
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .ml(px(8.))
                                        .font_family(mono())
                                        .text_size(px(12.))
                                        .text_color(c(Token::Ink3))
                                        .child(format!("adds {key}: to {whose} frontmatter")),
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

    /// The strip of Tensions, Proposed and the Table (28 px, mono).
    pub(crate) fn gx_list_strip(&self, scene: Option<&Scene>, cx: &mut Context<Self>) -> Div {
        let st = self.graph.read(cx).status();
        let scope = self.gx_scope();
        let tens = self.gx_tensions_of(scope.as_deref(), cx);
        let all = self.gx_tensions_of(None, cx).len();
        let pairs = {
            let mut s: Vec<_> = tens.iter().map(|t| t.areas).collect();
            s.dedup();
            s.len().max(usize::from(!tens.is_empty()))
        };
        let usd = |m: u64| format!("\u{24}{:.2}", m as f64 / 1e6);
        let parts: Vec<String> = match self.gx.mode {
            Mode::Tensions => vec![
                tension_line(tens.len(), pairs, all),
                "from Delu\u{2019}s contradiction notes".into(),
                "area names and \u{201c}on:\u{201d} words are taken from your notes".into(),
            ],
            Mode::Proposed => vec![
                format!("{} proposed", st.proposed),
                format!(
                    "relation checks: {} of {} this hour",
                    st.checks_used, st.checks_cap
                ),
                format!(
                    "{} of {} today, shared with Delu",
                    usd(st.spent_micro),
                    usd(st.cap_micro)
                ),
            ],
            _ => vec![
                {
                    let n = scene.map_or(0, |s| s.connections);
                    format!("{} connection{}", fmt_n(n), if n == 1 { "" } else { "s" })
                },
                format!(
                    "sorted by {}",
                    ["From", "Relation", "To", "Source", "Strength"][self.gx.sort.0.min(4)]
                ),
            ],
        };
        div()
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
            .children(parts.into_iter().map(|s| div().child(s).into_any_element()))
            .child(div().flex_1())
            .child(div().child(if self.gx.mode == Mode::Table {
                "\u{2191} \u{2193} move \u{b7} \u{21b5} open \u{b7} \u{2318}\u{21b5} open beside"
            } else {
                "on this device"
            }))
    }

    /// The Table view: one row per relation (spec 6.18).
    pub(crate) fn gx_table(&mut self, scene: &Scene, cx: &mut Context<Self>) -> AnyElement {
        struct Row {
            from: String,
            to: String,
            ty: EdgeType,
            proposed: bool,
            source: &'static str,
            strength: Option<f32>,
            evidence: String,
        }
        let mut rows: Vec<Row> = Vec::new();
        {
            let g = self.graph.read(cx);
            let Some(engine) = g.engine() else {
                return div().into_any_element();
            };
            for e in &scene.edges {
                if e.mask & self.gx.mask == 0 {
                    continue;
                }
                for (ty, id, proposed) in &e.rels {
                    if Filter::of(*ty).bit() & self.gx.mask == 0 {
                        continue;
                    }
                    let Some(v) = engine.edge(id) else { continue };
                    let name = |ep: &delu_graph::Endpoint| match ep {
                        delu_graph::Endpoint::Note { title, .. } => title.clone(),
                        _ => String::new(),
                    };
                    let source = match v.origin {
                        delu_graph::Origin::Authored if v.key.is_some() => "your key",
                        delu_graph::Origin::Authored => "you",
                        delu_graph::Origin::Computed => "Delu",
                        _ => "Delu",
                    };
                    let strength = matches!(ty, EdgeType::SimilarTo | EdgeType::SameQuestion)
                        .then_some(v.weight);
                    rows.push(Row {
                        from: name(&v.from),
                        to: name(&v.to),
                        ty: *ty,
                        proposed: *proposed,
                        source,
                        strength,
                        evidence: v
                            .quotes
                            .first()
                            .map(|q| q.exact.clone())
                            .unwrap_or_default(),
                    });
                }
            }
        }
        let (col, desc) = self.gx.sort;
        rows.sort_by(|a, b| {
            let o = match col {
                0 => a.from.cmp(&b.from),
                2 => a.to.cmp(&b.to),
                3 => a.source.cmp(b.source),
                4 => a
                    .strength
                    .partial_cmp(&b.strength)
                    .unwrap_or(std::cmp::Ordering::Equal),
                _ => rank(a.ty)
                    .cmp(&rank(b.ty))
                    .reverse()
                    .then(a.from.cmp(&b.from)),
            };
            if desc { o.reverse() } else { o }
        });
        rows.truncate(200);
        let widths = [160., 146., 166., 70., 82.];
        let head = |i: usize, label: &'static str, cx: &mut Context<Self>| {
            let on = i == col;
            let d = div()
                .id(SharedString::from(format!("th-{i}")))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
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
        let table = div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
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
                    .child(head(3, "Source", cx))
                    .child(head(4, "Strength", cx))
                    .child(head(5, "Evidence", cx)),
            )
            .children(rows.into_iter().enumerate().map(|(i, r)| {
                let f = Filter::of(r.ty);
                let label = if r.proposed {
                    format!("{} \u{b7} proposed", r.ty.label())
                } else {
                    r.ty.label().to_owned()
                };
                div()
                    .id(SharedString::from(format!("tr-{i}")))
                    .h(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl(px(20.))
                    .pr(px(14.))
                    .border_b_1()
                    .border_color(c(Token::Rule))
                    .text_size(px(13.))
                    .child(
                        div()
                            .w(px(widths[0]))
                            .pr(px(8.))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_weight(FontWeight(600.))
                            .child(r.from),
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
                            .child(r.to),
                    )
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
                            .child(r.evidence),
                    )
                    .into_any_element()
            }));
        div()
            .id("gx-table")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(table)
            .into_any_element()
    }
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
