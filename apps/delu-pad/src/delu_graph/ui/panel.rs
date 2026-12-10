//! The Connections panel (spec 6.2, mockup frames 1 to 4): the typed relationships of one note as a grouped list, with
//! the compass on top in Graph mode, the proposal card, and Confirm, Not related and Undo.

use delu_graph::{EdgeType, Endpoint, Hop, NoteKey, Status};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;

use super::atoms::{btn, btn_primary, c, icon_btn, kbd_s, kg_plum, mono, num, sample};
use super::compass;
use super::scene::Filter;
use super::{Mode, PanelTab, UndoToast, day_month};
use crate::app::Workspace;
use crate::delu_graph::core::ProposalCard;
use crate::delu_theme::Token;
use crate::design::icon;

pub(crate) const PANEL_W: f32 = 340.;

/// The room the panel must leave beside it for the page: the 620 measure and the left pad, handle, gap
/// and glyph gutter the desktop anatomy spends (about 848 px). Narrower than this, the panel is the
/// sheet, as on a phone (B2-12).
pub(crate) const PANEL_MIN_PANE: f32 = 848.;

fn serif() -> &'static str {
    "Newsreader"
}

fn prose_weight() -> FontWeight {
    FontWeight(if crate::theme::dark() { 370. } else { 400. })
}

/// "This note" / "Theirs" over a serif quote (.who + .q).
pub(crate) fn quote(who: &str, text: &str, lines: usize) -> Div {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .font_family(mono())
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(c(Token::Ink3))
                .child(who.to_owned()),
        )
        .child(
            div()
                .font_family(serif())
                .text_size(px(15.))
                .line_height(px(20.4))
                .font_weight(prose_weight())
                .text_color(c(Token::Ink))
                .line_clamp(lines)
                .child(text.to_owned()),
        )
}

pub(crate) fn title_of(h: &Hop) -> String {
    match &h.other {
        Endpoint::Note { title, .. } => title.clone(),
        Endpoint::Tag { name } => format!("#{name}"),
        Endpoint::Source { key, .. } => key.clone(),
        _ => String::new(),
    }
}

pub(crate) fn folder_of(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(d, _)| d.rsplit('/').next().unwrap_or(d).to_owned())
        .unwrap_or_default()
}

pub(crate) fn ago(at: i64) -> String {
    crate::ui::when_at(delu_doc::time::now(), (at.max(0) as u64) / 1000)
}

/// The reader's reason under the hairline, with its icon and mono footer. One builder for the
/// inspector card and the Proposed queue (design: 13 px reason, 11 px mono footer, under).
pub(crate) fn gx_reader_line(
    reason: String,
    footer: &str,
    probe: String,
    _cx: &mut Context<Workspace>,
) -> Div {
    let why = format!("{probe}-why");
    let foot = format!("{probe}-why-foot");
    div()
        .mt(px(9.))
        .pt(px(9.))
        .border_t_1()
        .border_color(c(Token::Rule))
        .flex()
        .gap(px(8.))
        .items_start()
        .text_size(px(13.))
        .line_height(px(18.5))
        .text_color(c(Token::Ink2))
        .child(
            div()
                .mt(px(2.))
                .child(icon("delu-mark", 16., c(Token::Ink3))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .debug_selector(move || why.clone())
                .child(reason)
                .child(
                    div()
                        .font_family(mono())
                        .text_size(px(11.))
                        .mt(px(3.))
                        .text_color(c(Token::Ink3))
                        .debug_selector(move || foot.clone())
                        .child(footer.to_owned()),
                ),
        )
}

impl Workspace {
    /// Opens a note by its library-relative path (case-insensitive).
    pub(crate) fn gx_open_note(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = self
            .entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case(rel))
            .map(|e| e.id.clone());
        if let Some(id) = id {
            self.open(&id, window, cx);
        }
    }

    /// Confirm: the key goes into the note's frontmatter, and one toast offers Undo for 8 seconds.
    pub(crate) fn gx_confirm(
        &mut self,
        card: &ProposalCard,
        me: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let from = me.filter(|m| card.left.as_str() == *m || card.right.as_str() == *m);
        let toast = match self.graph_confirm(&card.edge, from, window, cx) {
            Ok(done) => {
                crate::delu_face::play(crate::delu_face::Moment::Wiggle, cx);
                self.gx.drawn = Some((done.edge.clone(), web_time::Instant::now()));
                UndoToast {
                    text: done.toast(),
                    edge: Some(done.edge.clone()),
                }
            }
            Err(e) => UndoToast {
                text: e.to_string(),
                edge: None,
            },
        };
        self.gx.toast = Some(toast);
        self.gx_toast_timer(cx);
        cx.notify();
    }

    /// Confirm a tension from its edge id (the Tensions card has no proposal card).
    pub(crate) fn gx_confirm_id(
        &mut self,
        edge: &delu_graph::EdgeId,
        from_note: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let toast = match self.graph_confirm(edge, from_note, window, cx) {
            Ok(done) => {
                crate::delu_face::play(crate::delu_face::Moment::Wiggle, cx);
                self.gx.drawn = Some((done.edge.clone(), web_time::Instant::now()));
                UndoToast {
                    text: done.toast(),
                    edge: Some(done.edge.clone()),
                }
            }
            Err(e) => UndoToast {
                text: e.to_string(),
                edge: None,
            },
        };
        self.gx.toast = Some(toast);
        self.gx_toast_timer(cx);
        cx.notify();
    }

    pub(crate) fn gx_dismiss(&mut self, edge: &delu_graph::EdgeId, cx: &mut Context<Self>) {
        if let Err(e) = self.graph_dismiss(edge, cx) {
            self.gx.toast = Some(UndoToast {
                text: e.to_string(),
                edge: None,
            });
            self.gx_toast_timer(cx);
        }
        cx.notify();
    }

    /// Undo: the confirmation is taken back (proposed again), the frontmatter write undone.
    pub(crate) fn gx_undo(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(t) = self.gx.toast.take()
            && let Some(edge) = t.edge
            && let Err(e) = self.graph_take_back(&edge, true, window, cx)
        {
            self.gx.toast = Some(UndoToast {
                text: e.to_string(),
                edge: None,
            });
            self.gx_toast_timer(cx);
        }
        cx.notify();
    }

    /// One wake-up, 8 seconds after the toast appears, and nothing in between.
    fn gx_toast_timer(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(8))
                .await;
            let _ = this.update(cx, |w, cx| {
                w.gx.toast = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The toast: check icon, one line, Undo.
    pub(crate) fn gx_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.gx.toast.clone()?;
        let undo = t.edge.is_some();
        // The same bottom inset the strip takes: a phone's toast stays above the home indicator.
        let safe_bottom = if crate::delu_mobile::touch_targets() {
            crate::delu_mobile::env(cx).safe.bottom
        } else {
            0.
        };
        Some(
            div()
                .absolute()
                .bottom(px(20. + safe_bottom))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .h(px(44.))
                        .min_w(px(356.))
                        .pl(px(14.))
                        .pr(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Raised))
                        .shadow(crate::design::shadow::popover())
                        .text_size(px(13.))
                        .text_color(c(Token::Ink))
                        .child(icon("dl-check", 16., c(Token::Ink3)))
                        .child(div().child(t.text.replace('\u{60}', "")))
                        .when(undo, |d| {
                            d.child(
                                div().ml_auto().child(
                                    btn("gx-undo", "Undo")
                                        .child(kbd_s("\u{2318}Z", c(Token::Ink3)))
                                        .on_click(
                                            cx.listener(|w, _, window, cx| w.gx_undo(window, cx)),
                                        ),
                                ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    /// The proposal card (spec 6.20): the one shape a proposed relation takes.
    pub(crate) fn gx_proposal_card(
        &self,
        p: &ProposalCard,
        me: Option<&str>,
        focused: bool,
        id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mine_left = me == Some(p.left.as_str());
        let mine_right = me == Some(p.right.as_str());
        let (label, other, mine_q, their_q) = if mine_left {
            (
                format!("This note {}", p.label),
                p.right_title.clone(),
                p.left_quote.clone(),
                p.right_quote.clone(),
            )
        } else if mine_right {
            let l = match p.ty {
                EdgeType::Supports | EdgeType::ExpandsOn => {
                    format!("{} this note", capitalise(p.label))
                }
                _ => format!("This note {}", p.label),
            };
            (
                l,
                p.left_title.clone(),
                p.right_quote.clone(),
                p.left_quote.clone(),
            )
        } else {
            (
                capitalise(p.label),
                p.right_title.clone(),
                p.left_quote.clone(),
                p.right_quote.clone(),
            )
        };
        let f = Filter::of(p.ty);
        let key = p.will_write.1;
        let whose = if me == Some(p.will_write.0.as_str()) {
            "this note's".to_owned()
        } else if p.will_write.0 == p.left {
            format!("{}'s", p.left_title)
        } else {
            format!("{}'s", p.right_title)
        };
        let (e1, e2) = (p.clone(), p.edge.clone());
        let me1 = me.map(str::to_owned);
        let rel_open = if mine_left {
            p.right.as_str().to_owned()
        } else {
            p.left.as_str().to_owned()
        };
        div()
            .id(SharedString::from(id.to_owned()))
            .flex()
            .flex_col()
            .p(px(12.))
            .pt(px(10.))
            .pb(px(11.))
            .mx(px(-4.))
            .mb(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_dashed()
            .border_color(c(Token::Ink4))
            .bg(c(Token::Raised))
            .when(focused, |d| d.border_2().border_color(c(Token::Focus)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink2))
                    .child(sample(f, true, 28., c(Token::Raised)))
                    .child(label)
                    .child(
                        div()
                            .ml_auto()
                            .font_family(mono())
                            .font_weight(FontWeight::NORMAL)
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child(format!("proposed \u{b7} {}", ago(p.at))),
                    ),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight(650.))
                    .mt(px(5.))
                    .mb(px(8.))
                    .text_color(c(Token::Ink))
                    .child(other),
            )
            .child(quote("This note", &mine_q, 3))
            .child(div().h(px(6.)))
            .child(quote("Theirs", &their_q, 3))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(icon("dl-check", 12., c(Token::Ink3)))
                    .child("both passages found word for word"),
            )
            .child(gx_reader_line(
                p.reason.clone(),
                "Delu \u{b7} shown here only",
                "gx-proposal-panel".into(),
                cx,
            ))
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .gap(px(6.))
                    .child(
                        btn_primary(SharedString::from(format!("{id}-ok")), "Confirm")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .child(kbd_s("A", c(Token::Paper3)))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_confirm(&e1, me1.as_deref(), window, cx)
                            })),
                    )
                    .child(
                        btn(SharedString::from(format!("{id}-no")), "Not related")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .child(kbd_s("D", c(Token::Ink3)))
                            .on_click(cx.listener(move |w, _, _, cx| w.gx_dismiss(&e2, cx))),
                    )
                    .child(
                        btn(SharedString::from(format!("{id}-open")), "Open")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .child(kbd_s("\u{21b5}", c(Token::Ink3)))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&rel_open, window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .mt(px(9.))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(format!("Confirm adds {key}: to {whose} frontmatter")),
            )
            .into_any_element()
    }

    fn gx_group_head(
        &self,
        kind: Filter,
        text: &str,
        plum_tile: bool,
        count: usize,
        meta: Option<&str>,
    ) -> Div {
        let lead = if plum_tile {
            kg_plum(18.).into_any_element()
        } else if matches!(kind, Filter::Links | Filter::Backs | Filter::Expands) {
            icon("dl-arrow-r", 16., c(Token::Ink3)).into_any_element()
        } else {
            sample(kind, false, 28., c(Token::Paper)).into_any_element()
        };
        div()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .font_weight(FontWeight(600.))
            .text_color(c(Token::Ink3))
            .child(lead)
            .child(text.to_owned())
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .gap(px(6.))
                    .font_family(mono())
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(11.))
                    .children(meta.map(str::to_owned))
                    .child(count.to_string()),
            )
    }

    /// The groups of one note's connections, as the panel and the Graph's side panel show them.
    pub(crate) fn gx_groups(&mut self, me: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let groups = self.gx_connections(me, cx);
        let props = self.gx_proposals_of(me, cx);
        let hops = |tys: &[EdgeType]| -> Vec<Hop> {
            groups
                .iter()
                .filter(|(t, _)| tys.contains(t))
                .flat_map(|(_, h)| h.iter().cloned())
                .filter(|h| h.edge.status != Status::Proposed)
                .collect()
        };
        let mut out: Vec<AnyElement> = Vec::new();
        if !props.is_empty() {
            out.push(
                self.gx_group_head(
                    Filter::Backs,
                    "Proposed",
                    false,
                    props.len(),
                    Some("by Delu \u{b7}"),
                )
                .into_any_element(),
            );
            for (i, p) in props.iter().enumerate() {
                if i == 0 {
                    out.push(self.gx_proposal_card(p, Some(me), false, &format!("pc-{i}"), cx));
                } else {
                    let left = p.left.as_str() == me;
                    let rel = if left {
                        p.right.as_str()
                    } else {
                        p.left.as_str()
                    }
                    .to_owned();
                    let t = if left {
                        p.right_title.clone()
                    } else {
                        p.left_title.clone()
                    };
                    out.push(self.gx_row(
                        &format!("pr-{i}"),
                        if left { "\u{2192}" } else { "\u{2190}" },
                        &t,
                        &format!("{} \u{b7} proposed", p.label),
                        &rel,
                        false,
                        cx,
                    ));
                }
            }
        }
        let pulls = hops(&[EdgeType::PullsAgainst]);
        if !pulls.is_empty() {
            out.push(
                self.gx_group_head(Filter::Pulls, "Pulls against", true, pulls.len(), None)
                    .into_any_element(),
            );
            for (i, h) in pulls.iter().enumerate() {
                let rel = h
                    .other
                    .note()
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default();
                let (mine, theirs) = quotes_of(h, me);
                out.push(
                    div()
                        .id(SharedString::from(format!("tc-{i}")))
                        .flex()
                        .flex_col()
                        .p(px(12.))
                        .pt(px(9.))
                        .pb(px(10.))
                        .mx(px(-4.))
                        .rounded(px(10.))
                        .bg(c(Token::Well))
                        .cursor_pointer()
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .font_weight(FontWeight(600.))
                                .mb(px(6.))
                                .child(title_of(h))
                                .child(
                                    div()
                                        .ml_auto()
                                        .font_family(mono())
                                        .font_weight(FontWeight::NORMAL)
                                        .text_size(px(11.))
                                        .text_color(c(Token::Ink3))
                                        .child(day_month(h.edge.at)),
                                ),
                        )
                        .child(quote("This note", &mine, 2))
                        .child(div().h(px(6.)))
                        .child(quote("Theirs", &theirs, 2))
                        .on_click(
                            cx.listener(move |w, _, window, cx| {
                                w.gx_pick_or_open(&rel, window, cx)
                            }),
                        )
                        .into_any_element(),
                );
            }
        }
        let qs = hops(&[EdgeType::SameQuestion]);
        if !qs.is_empty() {
            out.push(
                self.gx_group_head(Filter::SameQuestion, "Same question", false, qs.len(), None)
                    .into_any_element(),
            );
            for (i, h) in qs.iter().enumerate() {
                let rel = h
                    .other
                    .note()
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default();
                let (mine, theirs) = quotes_of(h, me);
                let r2 = rel.clone();
                out.push(
                    div()
                        .id(SharedString::from(format!("sq-{i}")))
                        .flex()
                        .flex_col()
                        .pb(px(6.))
                        .cursor_pointer()
                        .child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(13.))
                                .child(
                                    div()
                                        .font_weight(FontWeight(600.))
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(title_of(h)),
                                )
                                .child(
                                    div()
                                        .font_family(mono())
                                        .text_size(px(11.))
                                        .text_color(c(Token::Ink3))
                                        .child(folder_of(&rel)),
                                ),
                        )
                        .child(q2(&mine, "this note"))
                        .child(q2(&theirs, "theirs"))
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.gx_pick_or_open(&r2, window, cx)),
                        )
                        .into_any_element(),
                );
            }
        }
        let agree = hops(&[EdgeType::Supports, EdgeType::ExpandsOn]);
        if !agree.is_empty() {
            out.push(
                self.gx_group_head(
                    Filter::Backs,
                    "Backs up \u{b7} Expands on",
                    false,
                    agree.len(),
                    Some("from your keys \u{b7}"),
                )
                .into_any_element(),
            );
            for (i, h) in agree.iter().enumerate() {
                let rel = h
                    .other
                    .note()
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default();
                let arrow = if from_me(h, me) {
                    "\u{2192}"
                } else {
                    "\u{2190}"
                };
                out.push(self.gx_row(
                    &format!("ag-{i}"),
                    arrow,
                    &title_of(h),
                    h.edge.ty.label(),
                    &rel,
                    false,
                    cx,
                ));
            }
        }
        let links = hops(&[EdgeType::LinksTo, EdgeType::Embeds, EdgeType::RelatesTo]);
        if !links.is_empty() {
            out.push(
                self.gx_group_head(Filter::Links, "Links", false, links.len(), None)
                    .into_any_element(),
            );
            for (i, h) in links.iter().enumerate() {
                let rel = h
                    .other
                    .note()
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default();
                let arrow = if from_me(h, me) {
                    "\u{2192}"
                } else {
                    "\u{2190}"
                };
                out.push(self.gx_row(
                    &format!("ln-{i}"),
                    arrow,
                    &title_of(h),
                    &folder_of(&rel),
                    &rel,
                    false,
                    cx,
                ));
            }
        }
        let sims = hops(&[EdgeType::SimilarTo]);
        if !sims.is_empty() {
            out.push(
                self.gx_group_head(
                    Filter::Similar,
                    "Similar",
                    false,
                    sims.len(),
                    Some("by meaning \u{b7}"),
                )
                .into_any_element(),
            );
            for (i, h) in sims.iter().enumerate() {
                let rel = h
                    .other
                    .note()
                    .map(|k| k.as_str().to_owned())
                    .unwrap_or_default();
                let sel = i == 0;
                let (mine, theirs) = quotes_of(h, me);
                let w = h.edge.weight;
                let r2 = rel.clone();
                let row = div()
                    .id(SharedString::from(format!("sm-{i}")))
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .child(
                        div()
                            .h(px(36.))
                            .mx(px(-8.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(6.))
                            .text_size(px(13.))
                            .when(sel, |d| d.bg(c(Token::Paper3)))
                            .child(
                                div()
                                    .font_weight(FontWeight(600.))
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(title_of(h)),
                            )
                            .child(
                                div()
                                    .w(px(40.))
                                    .h(px(3.))
                                    .rounded(px(2.))
                                    .bg(c(Token::Rule))
                                    .flex_none()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(w.clamp(0., 1.)))
                                            .rounded(px(2.))
                                            .bg(c(Token::Ink3)),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(mono())
                                    .text_size(px(11.))
                                    .text_color(c(Token::Ink3))
                                    .child(format!("{w:.2}")),
                            ),
                    )
                    .when(sel && !mine.is_empty(), |d| {
                        d.child(
                            div()
                                .pl(px(14.))
                                .pb(px(4.))
                                .child(quote("This note", &mine, 1))
                                .child(quote("Theirs", &theirs, 1))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(6.))
                                        .mt(px(8.))
                                        .child(
                                            btn("sm-open", "Open")
                                                .h(px(24.))
                                                .px(px(7.))
                                                .text_size(px(11.5))
                                                .child(kbd_s("\u{21b5}", c(Token::Ink3))),
                                        )
                                        .child(
                                            btn("sm-no", "Not related")
                                                .h(px(24.))
                                                .px(px(7.))
                                                .text_size(px(11.5))
                                                .child(kbd_s("D", c(Token::Ink3))),
                                        ),
                                ),
                        )
                    })
                    .on_click(
                        cx.listener(move |w, _, window, cx| w.gx_pick_or_open(&r2, window, cx)),
                    );
                out.push(row.into_any_element());
            }
        }
        let cites = hops(&[EdgeType::Cites]);
        if !cites.is_empty() {
            out.push(
                self.gx_group_head(Filter::Cites, "Cites", false, cites.len(), None)
                    .into_any_element(),
            );
            for (i, h) in cites.iter().enumerate() {
                out.push(
                    div()
                        .id(SharedString::from(format!("ci-{i}")))
                        .flex()
                        .flex_col()
                        .pb(px(6.))
                        .child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .text_size(px(13.))
                                .font_weight(FontWeight(600.))
                                .child(format!("Both cite {}", title_of(h))),
                        )
                        .into_any_element(),
                );
            }
        }
        let tags: Vec<(String, usize)> = {
            let g = self.graph.read(cx);
            let mut seen: Vec<(String, usize)> = Vec::new();
            if let (Some(e), Ok(k)) = (g.engine(), NoteKey::new(me)) {
                for (_, hubs) in e.shared(&k, EdgeType::Tagged).unwrap_or_default() {
                    for hub in hubs {
                        if let Endpoint::Tag { name } = hub {
                            match seen.iter_mut().find(|(n, _)| *n == name) {
                                Some(s) => s.1 += 1,
                                None => seen.push((name, 2)),
                            }
                        }
                    }
                }
            }
            seen
        };
        if !tags.is_empty() {
            out.push(
                self.gx_group_head(Filter::Tags, "Shares tags", false, tags.len(), None)
                    .into_any_element(),
            );
            out.push(
                div()
                    .flex()
                    .gap(px(6.))
                    .flex_wrap()
                    .pb(px(8.))
                    .font_family(mono())
                    .text_size(px(11.5))
                    .children(tags.into_iter().map(|(t, n)| {
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(c(Token::Rule))
                            .text_color(c(Token::Ink2))
                            .child(format!("#{t}"))
                            .child(
                                div()
                                    .ml(px(5.))
                                    .text_color(c(Token::Ink3))
                                    .child(n.to_string()),
                            )
                            .into_any_element()
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    /// A 36 px row: arrow, title, a meta line at the right.
    fn gx_row(
        &self,
        id: &str,
        arrow: &str,
        title: &str,
        meta: &str,
        rel: &str,
        sel: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rel = rel.to_owned();
        div()
            .id(SharedString::from(id.to_owned()))
            .h(px(36.))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .text_size(px(13.))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(sel, |d| d.bg(c(Token::Paper3)))
            .hover(|s| s.bg(c(Token::Paper3)))
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_center()
                    .font_family(mono())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(Token::Ink3))
                    .child(arrow.to_owned()),
            )
            .child(
                div()
                    .font_weight(FontWeight(600.))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .child(meta.to_owned()),
            )
            .on_click(cx.listener(move |w, _, window, cx| w.gx_pick_or_open(&rel, window, cx)))
            .into_any_element()
    }

    /// In the Graph a row selects the note; in the editor it opens it.
    pub(crate) fn gx_pick_or_open(
        &mut self,
        rel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view == crate::app::View::Graph {
            self.gx_select(Some(rel.to_owned()), cx);
        } else {
            self.gx_open_note(rel, window, cx);
        }
    }

    fn gx_groups_empty(&self, me: &str, cx: &Context<Self>) -> bool {
        self.gx_connections(me, cx).is_empty() && self.gx_proposals_of(me, cx).is_empty()
    }

    /// The panel's Linked here, both kinds of link: @mentions (`Workspace::linked_here`,
    /// lines included) and `[[wiki]]` links, which parsed docs carry as `delu-wiki:` marks
    /// rather than DocLinks — the listing named the linking notes
    /// (`SharedStore::wiki_backlinks`, the sidebar's scan, no file read), and each such note
    /// is parsed here once for its quoted lines. Cached per note and entries generation in
    /// the Memo, so a draw never re-reads files.
    pub(crate) fn gx_linked_lines(&mut self) -> Rc<Vec<crate::editor::links::Backlink>> {
        let Some(id) = self.current.clone() else {
            return Rc::new(Vec::new());
        };
        let generation = self.entries.generation();
        if let Some((at, g, list)) = &self.gx.memo.borrow().linked
            && at == &id
            && g == &generation
        {
            return list.clone();
        }
        let stem = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| {
                std::path::Path::new(&e.meta.rel)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        let mut wiki_lines: std::collections::HashMap<String, Vec<crate::model::DocLink>> =
            std::collections::HashMap::new();
        for linker in self.store.wiki_backlinks(&stem) {
            if linker == id {
                continue;
            }
            let Ok(doc) = self
                .store
                .with(Some(&linker), |s| s.load_for_edit(&linker, true))
            else {
                continue;
            };
            let mut lines: Vec<crate::model::DocLink> = Vec::new();
            let mut ord = 0;
            doc.for_each_block(|b| {
                let here = ord;
                ord += 1;
                let wiki = b.text.spans().any(|(_, m)| {
                    m.link
                        .as_deref()
                        .and_then(|l| l.strip_prefix("delu-wiki:"))
                        .is_some_and(|raw| delu_doc::markdown::wiki_names_page(raw, &stem))
                });
                if !wiki {
                    return;
                }
                let line = b
                    .text
                    .spans()
                    .map(|(r, m)| {
                        (
                            b.text.text[r].to_owned(),
                            m.inline
                                .as_ref()
                                .and_then(|i| i.doc_link())
                                .map(|l| l.id.clone()),
                        )
                    })
                    .collect();
                lines.push(crate::model::DocLink {
                    target: id.clone(),
                    block: here,
                    line,
                });
            });
            if !lines.is_empty() {
                wiki_lines.insert(linker, lines);
            }
        }
        let mentions: std::collections::HashMap<String, Vec<crate::model::DocLink>> = self
            .linked_here(&id)
            .into_iter()
            .map(|b| (b.id, b.lines))
            .collect();
        let mut out: Vec<crate::editor::links::Backlink> = Vec::new();
        for e in self.entries.iter() {
            if e.id == id {
                continue;
            }
            let mut lines = mentions.get(&e.id).cloned().unwrap_or_default();
            if let Some(w) = wiki_lines.get(&e.id) {
                for l in w {
                    if !lines.iter().any(|m| m.block == l.block) {
                        lines.push(l.clone());
                    }
                }
            }
            lines.sort_by_key(|l| l.block);
            if !lines.is_empty() {
                out.push(crate::editor::links::Backlink {
                    id: e.id.clone(),
                    lines,
                });
            }
        }
        let out = Rc::new(out);
        self.gx.memo.borrow_mut().linked = Some((id, generation, out.clone()));
        out
    }

    /// The Linked here section at the top of the panel's List: the notes linking to this one
    /// (`gx_linked_lines`), each quoted line opening that note at its block. `None`
    /// when nothing links here.
    fn gx_linked_here_section(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let here = self.gx_linked_lines();
        if here.is_empty() {
            return None;
        }
        let mut out: Vec<AnyElement> = vec![
            self.gx_group_head(Filter::Links, "Linked here", false, here.len(), None)
                .into_any_element(),
        ];
        for (bi, b) in here.iter().enumerate() {
            let title = self
                .entries
                .iter()
                .find(|e| e.id == b.id)
                .map_or_else(String::new, |e| e.title.clone());
            out.push(
                div()
                    .debug_selector(move || format!("gx-linked-title-{bi}"))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight(600.))
                    .child(title)
                    .into_any_element(),
            );
            for (li, d) in b.lines.iter().enumerate() {
                let text: String = d.line.iter().map(|(seg, _)| seg.as_str()).collect();
                let text = text.trim().to_owned();
                if text.is_empty() {
                    continue;
                }
                let (target, ordinal) = (b.id.clone(), d.block);
                out.push(
                    div()
                        .id(SharedString::from(format!("lh-{bi}-{li}")))
                        .debug_selector(move || format!("gx-linked-line-{bi}-{li}"))
                        .flex()
                        .gap(px(8.))
                        .mx(px(-8.))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(Token::Paper3)))
                        .child(
                            div()
                                .w(px(14.))
                                .flex_none()
                                .text_center()
                                .font_family(mono())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c(Token::Ink3))
                                .child("\u{2190}"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(c(Token::Ink2))
                                .child(text),
                        )
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.open_at(&target, ordinal, window, cx)
                        }))
                        .into_any_element(),
                );
            }
        }
        Some(
            div()
                .debug_selector(|| "gx-linked-here".into())
                .flex()
                .flex_col()
                .children(out)
                .into_any_element(),
        )
    }

    /// The List / Graph / Tensions switch under the panel header, three equal segments
    /// across the panel's width (the mockup's `.seg` grid).
    fn gx_panel_tabs(&self, cx: &mut Context<Self>) -> Div {
        let tab = self.gx.panel_tab;
        let one = |label: &'static str, value: PanelTab, cx: &mut Context<Self>| {
            let on = tab == value;
            div()
                .id(SharedString::from(format!("cx-seg-{label}")))
                .when(cfg!(test), |d| {
                    let name = format!("cx-seg-{label}");
                    d.debug_selector(move || name.clone())
                })
                .flex_1()
                .h(px(22.))
                .px(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_size(px(12.))
                .whitespace_nowrap()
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
                    w.gx.panel_tab = value;
                    if value == PanelTab::Graph {
                        w.gx.local_opened = w.gx.local_opened.saturating_add(1);
                    }
                    cx.notify();
                }))
        };
        div()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Paper2))
            .child(one("List", PanelTab::List, cx))
            .child(one("Graph", PanelTab::Graph, cx))
            .child(one("Tensions", PanelTab::Tensions, cx))
    }

    /// The compass of one note at w by h, with a 24 px hit area on each neighbour.
    pub(crate) fn gx_compass(
        &mut self,
        me: &str,
        w: f32,
        h: f32,
        axis: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let hops = self.gx_neighbours1(me, cx);
        let nodes = compass::build(&hops, me, 72.);
        let hits = nodes.clone();
        let mut host = div()
            .relative()
            .flex_none()
            .mx_auto()
            .h(px(h))
            .w(px(w))
            .bg(c(Token::Paper))
            .child(compass::element(nodes, w, h, axis, false));
        for (i, n) in hits.into_iter().enumerate().filter(|(_, n)| n.fold == 0) {
            let rel = n.path.clone();
            host = host.child(
                div()
                    .id(SharedString::from(format!("cn-{i}")))
                    .absolute()
                    .left(px(w / 2. + n.p[0] - 12.))
                    .top(px(h / 2. - 4. + n.p[1] - 12.))
                    .size(px(24.))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |ws, _, window, cx| ws.gx_pick_or_open(&rel, window, cx)),
                    ),
            );
        }
        host
    }

    /// The 340 px column beside the note: header, the compass (Graph tab), the List's groups
    /// under Linked here, or this note's tensions, and the footer.
    ///
    /// `pane_w` is the page pane (the window less the sidebar). Where the panel would leave less than
    /// the text measure's side of the pane it is the phone's sheet instead (owner, 5 Dec 2026), so the
    /// measure never shrinks for the panel.
    pub(crate) fn gx_panel(&mut self, pane_w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.gx.note_connections {
            return None;
        }
        let me = self.reader.path.clone()?;
        let count = self.gx_chip(cx).map_or(0, |c| c.0);
        let tab = self.gx.panel_tab;
        let section = (tab == PanelTab::List)
            .then(|| self.gx_linked_here_section(cx))
            .flatten();
        let body = if tab == PanelTab::Tensions {
            div()
                .debug_selector(|| "gx-panel-tensions".into())
                .child(self.gx_tensions_body(Some(&me), true, true, cx))
                .into_any_element()
        } else if self.gx_groups_empty(&me, cx) && section.is_none() {
            div().flex().flex_col().pt(px(20.)).gap(px(10.)).text_size(px(13.)).text_color(c(Token::Ink2))
                .child(div().font_weight(FontWeight(650.)).text_color(c(Token::Ink)).child("No connections yet"))
                .child(div().child("Link a note with [[ or keep writing. Similar notes appear once earlier-note search is on."))
                .into_any_element()
        } else {
            let groups = self.gx_groups(&me, cx);
            div()
                .flex()
                .flex_col()
                .children(section)
                .children(groups)
                .into_any_element()
        };
        let axis = self.gx.local_opened <= 3;
        let compass_el = (tab == PanelTab::Graph).then(|| {
            self.gx_compass(&me, PANEL_W, 260., axis, cx)
                .border_b_1()
                .border_color(c(Token::Rule))
        });
        // on a phone the column is a sheet over the foot of the note (design/ideas/phone-connections.png),
        // and so it is wherever a column would eat into the measure (B2-12)
        let sheet = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
            || pane_w - PANEL_W < PANEL_MIN_PANE;
        let seg_el = self.gx_panel_tabs(cx);
        Some(
            div()
                .id("gx-panel")
                .debug_selector(|| "gx-panel".into())
                .flex()
                .flex_col()
                .flex_none()
                .when(!sheet, |d| {
                    d.w(px(PANEL_W))
                        .h_full()
                        .border_l_1()
                        .border_color(c(Token::Rule))
                })
                .when(sheet, |d| {
                    d.debug_selector(|| "gx-panel-sheet".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(gpui::relative(0.62))
                        .rounded_t(px(16.))
                        .border_t_1()
                        .border_color(c(Token::Rule2))
                        .shadow(crate::design::shadow::popover())
                        .occlude()
                })
                .min_h_0()
                .bg(c(Token::Paper))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .border_b_1()
                        .border_color(c(Token::Rule))
                        .child(
                            div()
                                .h(px(44.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .pl(px(16.))
                                .pr(px(8.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight(650.))
                                        .child("Connections"),
                                )
                                .child(num(count.to_string()))
                                .child(
                                    div()
                                        .ml_auto()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(
                                            icon_btn("cx-filters", "dl-filter")
                                                .size(px(40.))
                                                .when(cfg!(test), |d| {
                                                    d.debug_selector(|| "cx-filters".into())
                                                })
                                                .on_click(cx.listener(|w, _, _, cx| {
                                                    // the filter glyph opens the Graph's filters (UI audit
                                                    // F11): the local graph has no sheet of its own, so the
                                                    // full Graph opens with its filters already up
                                                    w.gx_open(Mode::Graph, cx);
                                                    w.gx.filters = true;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            icon_btn("cx-open-graph", "dl-graph")
                                                .size(px(40.))
                                                .when(cfg!(test), |d| {
                                                    d.debug_selector(|| "cx-open-graph".into())
                                                })
                                                .on_click(cx.listener(|w, _, _, cx| {
                                                    w.gx_open(Mode::Graph, cx)
                                                })),
                                        )
                                        .child(
                                            icon_btn("cx-close", "dl-x").size(px(40.)).on_click(
                                                cx.listener(|w, _, _, cx| {
                                                    w.gx.note_connections = false;
                                                    cx.notify();
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(div().px(px(16.)).pb(px(8.)).child(seg_el)),
                )
                .children(compass_el)
                .child(
                    div()
                        .id("gx-panel-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.gx.scroll)
                        .pl(px(16.))
                        .pr(px(12.))
                        .child(body),
                )
                .child(
                    div()
                        .h(px(28.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px(px(16.))
                        .border_t_1()
                        .border_color(c(Token::Rule))
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child("found on this device \u{b7} updated just now"),
                )
                .into_any_element(),
        )
    }
}

impl Workspace {
    /// Whether the Connections panel is drawn as the phone's sheet this frame: on a compact layout,
    /// or where the 340 px column would take room from the text measure (B2-12).
    #[cfg(any(target_family = "wasm", target_os = "android", test))]
    pub(crate) fn gx_panel_is_sheet(&self, window: &Window) -> bool {
        let layout = crate::delu_mobile::metrics::current();
        let vw = f32::from(window.viewport_size().width);
        let pane_w =
            crate::delu_mobile::pane_width(layout, vw, self.sidebar_open, self.sidebar_w(window));
        layout == crate::delu_mobile::Layout::Compact || pane_w - PANEL_W < PANEL_MIN_PANE
    }

    /// Esc closes the Connections sheet before the note behind it: the sheet is the top layer, so a
    /// block selection is cleared only on the next Esc (QA 52 F4). True when it closed one.
    #[cfg(any(target_family = "wasm", target_os = "android", test))]
    pub(crate) fn close_connections_sheet(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.view == crate::app::View::Doc
            && self.gx.note_connections
            && self.reader.path.is_some()
            && self.gx_panel_is_sheet(window)
        {
            self.gx.note_connections = false;
            cx.notify();
            return true;
        }
        false
    }

    /// Esc closes the Connections panel before the note behind it — the phone's sheet and the
    /// margin's place at 1440 alike (the spec's "close (Esc)", QA 54 F): the panel is the top
    /// layer, so a block selection is cleared only on the next Esc (QA 52 F4). True when it
    /// closed one.
    pub(crate) fn close_connections(&mut self, cx: &mut Context<Self>) -> bool {
        if self.view == crate::app::View::Doc
            && self.gx.note_connections
            && self.reader.path.is_some()
        {
            self.gx.note_connections = false;
            cx.notify();
            return true;
        }
        false
    }
}

fn from_me(h: &Hop, me: &str) -> bool {
    h.edge.from.note().is_some_and(|k| k.as_str() == me)
}

pub(crate) fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The two quotes of a relation as (this note's, theirs).
pub(crate) fn quotes_of(h: &Hop, me: &str) -> (String, String) {
    let mine = h
        .edge
        .quotes
        .iter()
        .find(|q| q.note.as_str() == me)
        .map(|q| q.exact.clone())
        .unwrap_or_default();
    let theirs = h
        .edge
        .quotes
        .iter()
        .find(|q| q.note.as_str() != me)
        .map(|q| q.exact.clone())
        .unwrap_or_default();
    (mine, theirs)
}

/// One question and whose it is, on a line (.q2).
fn q2(text: &str, who: &str) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .min_h(px(22.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(serif())
                .text_size(px(15.))
                .line_height(px(20.4))
                .font_weight(prose_weight())
                .text_color(c(Token::Ink))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(text.to_owned()),
        )
        .child(
            div()
                .flex_none()
                .font_family(mono())
                .text_size(px(11.))
                .text_color(c(Token::Ink3))
                .child(who.to_owned()),
        )
}
