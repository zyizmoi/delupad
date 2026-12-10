//! The Connections panel (spec 6.2, mockup frames 1 to 4): the typed relationships of one note as a grouped list, with
//! the compass on top in Graph mode, the proposal card, and Confirm, Not related and Undo.

use delu_graph::{EdgeType, Endpoint, Hop, NoteKey, Status};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;

use super::atoms::{btn, btn_primary, c, icon_btn, kbd_s, kg_plum, mono, num, sample};
use super::compass;
use super::scene::Filter;
use super::{ExpandedRow, Mode, PanelPreview, PanelTab, UndoToast, day_month};
use crate::app::Workspace;
use crate::delu_graph::core::ProposalCard;
use crate::delu_theme::Token;
use crate::design::icon;

pub(crate) const PANEL_W: f32 = 340.;

/// The room the panel must leave beside it for the page: the 620 measure and the left pad, handle, gap
/// and glyph gutter the desktop anatomy spends (about 848 px). Narrower than this, the panel is the
/// sheet, as on a phone (B2-12).
pub(crate) const PANEL_MIN_PANE: f32 = 848.;

/// The writing pause (slice D): the live query runs 1.5 s after the caret paragraph
/// last changed, and only then. Never per keystroke, never at idle (spec §1.6).
pub(crate) const LIVE_PAUSE_MS: u64 = 1_500;

/// The paragraph gate for a live query: at least this many words, mirroring the
/// reader's retrieval floor (`retrieve::MIN_WORDS`).
pub(crate) const LIVE_MIN_WORDS: usize = 5;

/// How much of a hit block is quoted, as `passage_evidence` in the engine cuts it.
const LIVE_PASSAGE_CHARS: usize = 240;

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

/// What a preview card shows and where its Open lands, resolved from an [`ExpandedRow`]
/// against the open note: the other note's path and title, its quoted passage (when the
/// graph has one on device), the block that passage stands in and the words to select
/// there. `needle` is the quote verbatim; when the passage was edited since, Open
/// scrolls only.
struct PreviewData {
    rel: String,
    title: String,
    quote: String,
    block: Option<usize>,
    needle: String,
    edge: Option<delu_graph::EdgeId>,
    similar: bool,
    live: Option<usize>,
    meta: String,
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

    /// The preview's Open: open `rel` at its `block_ordinal`th block with `needle`
    /// selected, so the quoted words the preview showed are highlighted in the note
    /// it lands on. Mirrors `open_at` (the block walk and the scroll); the selection
    /// is the highlight and dies with the next caret move — nothing is written or
    /// persisted. A needle no longer in its block scrolls only. The preview that
    /// opened it is dropped here: leaving this note already captured it into the
    /// history entry (`try_open` -> `remember_scroll` -> `nav_capture`), so Back
    /// restores it from there.
    pub(crate) fn gx_open_at_quote(
        &mut self,
        rel: &str,
        block_ordinal: usize,
        needle: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self
            .entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case(rel))
            .map(|e| e.id.clone());
        let Some(id) = id else {
            return;
        };
        if !self.try_open(&id, window, cx) {
            return;
        }
        self.gx.expanded = None;
        let Some(ed) = self.editor.clone() else {
            return;
        };
        ed.update(cx, |e, cx| {
            let mut n = 0;
            let mut target = None;
            e.core.doc.for_each_block(|b| {
                if n == block_ordinal {
                    target = Some(b.id);
                }
                n += 1;
            });
            if let Some(b) = target {
                e.scroll_to_block(b, cx);
            }
            let _ = e.select_exact_in_block(block_ordinal, needle);
            cx.notify();
        });
    }

    /// The line linking `me` and `other` in whichever direction it runs, as
    /// (block ordinal, joined line text): outgoing from this note's saved links,
    /// incoming from the panel's Linked here lines. `None` for an embed with no line.
    fn gx_link_line(&mut self, me: &str, other_rel: &str) -> Option<(usize, String)> {
        let join = |line: &[(String, Option<String>)]| -> String {
            line.iter()
                .map(|(seg, _)| seg.as_str())
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let entry = |rel: &str| {
            self.entries
                .iter()
                .find(|e| e.meta.rel.eq_ignore_ascii_case(rel))
                .map(|e| (e.id.clone(), e.title.clone()))
        };
        let (other_id, _) = entry(other_rel)?;
        if let Some((me_id, _)) = entry(me) {
            let outgoing = self
                .entries
                .iter()
                .find(|e| e.id == me_id)
                .and_then(|e| e.links.iter().find(|l| l.target == other_id))
                .map(|l| (l.block, join(&l.line)))
                .filter(|(_, text)| !text.is_empty());
            if outgoing.is_some() {
                return outgoing;
            }
        }
        self.gx_linked_lines()
            .iter()
            .find(|b| b.id == other_id)
            .and_then(|b| b.lines.first())
            .map(|l| (l.block, join(&l.line)))
            .filter(|(_, text)| !text.is_empty())
    }

    /// Resolve one expanded row against the open note (see [`PreviewData`]). Quotes
    /// come from the memoised `gx_why` (stored quotes, or the Similar evidence pair),
    /// then the hop's stored quotes; link rows prefer the whole linking line. All of
    /// it is already on device — a preview never reads a file per tap beyond what
    /// `gx_why` memoises and Linked here caches.
    fn gx_preview_data(
        &mut self,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> Option<PreviewData> {
        let me = self.reader.path.clone()?;
        let title_for = |entries: &crate::entries::Entries, rel: &str| {
            entries
                .iter()
                .find(|e| e.meta.rel.eq_ignore_ascii_case(rel))
                .map(|e| e.title.clone())
                .unwrap_or_else(|| {
                    rel.rsplit('/')
                        .next()
                        .unwrap_or(rel)
                        .trim_end_matches(".md")
                        .to_owned()
                })
        };
        let meta_for = |block: Option<usize>, rel: &str, at: Option<i64>| {
            let mut parts: Vec<String> = Vec::new();
            if let Some(b) = block {
                parts.push(format!("\u{b6}{}", b + 1));
            }
            let folder = folder_of(rel);
            if !folder.is_empty() {
                parts.push(folder);
            }
            if let Some(at) = at {
                parts.push(day_month(at));
            }
            parts.join(" \u{b7} ")
        };
        match row {
            ExpandedRow::Edge { edge, other } => {
                let hop = self
                    .gx_connections(&me, cx)
                    .iter()
                    .flat_map(|(_, hs)| hs.iter())
                    .find(|h| {
                        &h.edge.id == edge
                            || h.other
                                .note()
                                .is_some_and(|k| k.as_str().eq_ignore_ascii_case(other))
                    })
                    .cloned();
                let theirs = self
                    .gx_why(edge, cx)
                    .iter()
                    .find(|q| q.note.as_str() != me)
                    .cloned()
                    .or_else(|| {
                        hop.as_ref().and_then(|h| {
                            h.edge
                                .quotes
                                .iter()
                                .find(|q| q.note.as_str() != me)
                                .cloned()
                        })
                    })
                    .or_else(|| {
                        hop.as_ref().and_then(|h| {
                            self.gx_why(&h.edge.id, cx)
                                .iter()
                                .find(|q| q.note.as_str() != me)
                                .cloned()
                        })
                    });
                let ty = hop.as_ref().map(|h| h.edge.ty);
                let link_line = matches!(
                    ty,
                    Some(EdgeType::LinksTo | EdgeType::Embeds | EdgeType::RelatesTo)
                )
                .then(|| self.gx_link_line(&me, other))
                .flatten();
                let (quote, block) = match (link_line, theirs) {
                    (Some((b, line)), _) => (line, Some(b)),
                    (None, Some(q)) => (q.exact.clone(), Some(q.block as usize)),
                    (None, None) => (String::new(), None),
                };
                Some(PreviewData {
                    rel: other.clone(),
                    title: title_for(&self.entries, other),
                    needle: quote.clone(),
                    quote,
                    block,
                    edge: Some(
                        hop.as_ref()
                            .map_or_else(|| edge.clone(), |h| h.edge.id.clone()),
                    ),
                    similar: ty == Some(EdgeType::SimilarTo),
                    live: None,
                    meta: meta_for(block, other, hop.as_ref().map(|h| h.edge.at)),
                })
            }
            ExpandedRow::Linked { from, block } => {
                let entry = self.entries.iter().find(|e| &e.id == from)?;
                let rel = entry.meta.rel.clone();
                let quote = self
                    .gx_linked_lines()
                    .iter()
                    .find(|b| &b.id == from)
                    .and_then(|b| b.lines.iter().find(|l| l.block as u32 == *block))
                    .map(|l| {
                        l.line
                            .iter()
                            .map(|(seg, _)| seg.as_str())
                            .collect::<String>()
                            .trim()
                            .to_owned()
                    })
                    .unwrap_or_default();
                let block = Some(*block as usize);
                Some(PreviewData {
                    rel: rel.clone(),
                    title: title_for(&self.entries, &rel),
                    needle: quote.clone(),
                    quote,
                    block,
                    edge: None,
                    similar: false,
                    live: None,
                    meta: meta_for(block, &rel, None),
                })
            }
            ExpandedRow::Live { note, block, basis } => {
                let idx = self.gx.live_hits.iter().position(|h| {
                    h.key.as_str() == note
                        && h.block == *block
                        && delu_graph::content_hash(&h.hit_text) == *basis
                })?;
                let hit = &self.gx.live_hits[idx];
                Some(PreviewData {
                    rel: note.clone(),
                    title: title_for(&self.entries, note),
                    needle: hit.quote.clone(),
                    quote: hit.quote.clone(),
                    block: Some(*block as usize),
                    edge: None,
                    similar: false,
                    live: Some(idx),
                    meta: meta_for(Some(*block as usize), note, None),
                })
            }
        }
    }

    /// The preview card for one expanded row: the other note's passage in serif, its
    /// context line, and the explicit actions — Open note (the only way a preview
    /// navigates), Not related on a Similar row, and Close preview. A sibling under
    /// its row, never a child of the clickable row element.
    pub(crate) fn gx_preview_card(
        &mut self,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(d) = self.gx_preview_data(row, cx) else {
            return div().into_any_element();
        };
        let (rel, block, needle) = (d.rel.clone(), d.block.unwrap_or(0), d.needle.clone());
        let dismiss = d.edge.clone().filter(|_| d.similar);
        div()
            .id("gx-preview-card")
            .debug_selector(|| "gx-preview".into())
            .flex()
            .flex_col()
            .gap(px(6.))
            .mx(px(-4.))
            .mt(px(2.))
            .mb(px(8.))
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .child(
                div()
                    .font_family(mono())
                    .font_weight(FontWeight(650.))
                    .text_size(px(10.5))
                    .text_color(c(Token::Ink3))
                    .child("PREVIEW \u{b7} IN THIS NOTE"),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink))
                    .child(d.title.clone()),
            )
            .child(if d.quote.is_empty() {
                div()
                    .text_size(px(13.))
                    .text_color(c(Token::Ink3))
                    .child("No passage is saved for this connection yet.")
                    .into_any_element()
            } else {
                quote("Theirs", &d.quote, 3).into_any_element()
            })
            .when(!d.meta.is_empty(), |x| {
                x.child(
                    div()
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(d.meta.clone()),
                )
            })
            .child(
                div()
                    .mt(px(4.))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        btn_primary("gx-preview-open", "Open note")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-preview-open".into())
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_at_quote(&rel, block, &needle, window, cx)
                            })),
                    )
                    .when(dismiss.is_some(), |x| {
                        let edge = dismiss.clone().expect("similar preview has its edge");
                        x.child(
                            btn("gx-preview-no", "Not related")
                                .h(px(28.))
                                .px(px(10.))
                                .text_size(px(12.5))
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.gx.expanded = None;
                                    w.gx_dismiss(&edge, cx);
                                })),
                        )
                    })
                    .when(d.live.is_some(), |x| {
                        let idx = d.live.expect("live preview has its hit");
                        x.child(
                            btn("gx-preview-no", "Not related")
                                .h(px(28.))
                                .px(px(10.))
                                .text_size(px(12.5))
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.gx.expanded = None;
                                    w.gx_live_dismiss(idx, cx);
                                })),
                        )
                    })
                    .child(
                        btn("gx-preview-close", "Close preview")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.expanded = None;
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The preview card under `row` when it is the expanded one, else `None`. Never on
    /// the Graph surface: there a row tap selects (the Graph branch of
    /// `gx_pick_or_open`), and a preview left over from the editor panel must not
    /// sprout a card in the side panel.
    pub(crate) fn gx_preview_under(
        &mut self,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.view == crate::app::View::Graph {
            return None;
        }
        if self.gx.expanded.as_ref().is_some_and(|p| &p.row == row) {
            Some(self.gx_preview_card(row, cx))
        } else {
            None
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
        let meta_el = div()
            .ml_auto()
            .flex()
            .gap(px(6.))
            .font_family(mono())
            .font_weight(FontWeight::NORMAL)
            .text_size(px(11.))
            .children(meta.map(str::to_owned))
            .child(count.to_string());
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
            .child(meta_el)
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
                    let row_ref = ExpandedRow::Edge {
                        edge: p.edge.clone(),
                        other: rel.clone(),
                    };
                    out.push(self.gx_row(
                        &format!("pr-{i}"),
                        if left { "\u{2192}" } else { "\u{2190}" },
                        &t,
                        &format!("{} \u{b7} proposed", p.label),
                        &row_ref,
                        cx,
                    ));
                    if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                        out.push(preview);
                    }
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
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                let pick = row_ref.clone();
                out.push(
                    div()
                        .id(SharedString::from(format!("tc-{i}")))
                        .debug_selector(move || format!("gx-tension-row-{i}"))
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
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx_pick_or_open(pick.clone(), window, cx)
                        }))
                        .into_any_element(),
                );
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                let pick = row_ref.clone();
                out.push(
                    div()
                        .id(SharedString::from(format!("sq-{i}")))
                        .debug_selector(move || format!("gx-sq-row-{i}"))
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
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx_pick_or_open(pick.clone(), window, cx)
                        }))
                        .into_any_element(),
                );
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                out.push(self.gx_row(
                    &format!("ag-{i}"),
                    arrow,
                    &title_of(h),
                    h.edge.ty.label(),
                    &row_ref,
                    cx,
                ));
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                out.push(self.gx_row(
                    &format!("ln-{i}"),
                    arrow,
                    &title_of(h),
                    &folder_of(&rel),
                    &row_ref,
                    cx,
                ));
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                let sel = self.gx.expanded.as_ref().is_some_and(|p| p.row == row_ref);
                let w = h.edge.weight;
                let pick = row_ref.clone();
                let row = div()
                    .id(SharedString::from(format!("sm-{i}")))
                    .debug_selector(move || format!("gx-similar-row-{i}"))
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
                            .cursor_pointer()
                            .when(sel, |d| d.bg(c(Token::Paper3)))
                            .hover(|s| s.bg(c(Token::Paper3)))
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
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx_pick_or_open(pick.clone(), window, cx)
                    }));
                out.push(row.into_any_element());
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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

    /// A 36 px row: arrow, title, a meta line at the right. Its tap goes through
    /// [`Self::gx_pick_or_open`] with the row it names: a preview in the editor
    /// panel and sheet, a selection on the Graph. The expanded row stands shaded.
    fn gx_row(
        &self,
        id: &str,
        arrow: &str,
        title: &str,
        meta: &str,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = row.clone();
        let sel = self.gx.expanded.as_ref().is_some_and(|p| p.row == row);
        let name = id.to_owned();
        let pick = row.clone();
        div()
            .id(SharedString::from(id.to_owned()))
            .debug_selector(move || name.clone())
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
            .on_click(
                cx.listener(move |w, _, window, cx| w.gx_pick_or_open(pick.clone(), window, cx)),
            )
            .into_any_element()
    }

    /// The other note's library path for a row, for the Graph branch's selection: an
    /// edge row carries it, a Linked row's is its entry's path.
    fn gx_row_rel(&self, row: &ExpandedRow) -> Option<String> {
        match row {
            ExpandedRow::Edge { other, .. } => (!other.is_empty()).then(|| other.clone()),
            ExpandedRow::Linked { from, .. } => self
                .entries
                .iter()
                .find(|e| &e.id == from)
                .map(|e| e.meta.rel.clone()),
            ExpandedRow::Live { note, .. } => Some(note.clone()),
        }
    }

    /// Preview a row in place (the editor surface): expand it under its row, or
    /// collapse it when it is the one already open. Never navigates.
    pub(crate) fn gx_preview_row(&mut self, row: ExpandedRow, cx: &mut Context<Self>) {
        let open = self.gx.expanded.as_ref().is_some_and(|p| p.row == row);
        self.gx.expanded = if open {
            None
        } else {
            Some(PanelPreview {
                row,
                compare: false,
            })
        };
        cx.notify();
    }

    /// One gesture model by surface: in the Graph a row (or mini-graph node) selects
    /// its note, as the canvas does; in the editor panel and phone sheet it previews
    /// in place and never opens. Only the preview's own Open button navigates.
    pub(crate) fn gx_pick_or_open(
        &mut self,
        row: ExpandedRow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view == crate::app::View::Graph {
            if let Some(rel) = self.gx_row_rel(&row) {
                self.gx_select(Some(rel), cx);
            }
        } else {
            self.gx_preview_row(row, cx);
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
    /// (`gx_linked_lines`). A quoted line previews in place like every other row; only
    /// the preview's Open opens its note, at that block with the line highlighted.
    /// `None` when nothing links here.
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
                let row_ref = ExpandedRow::Linked {
                    from: b.id.clone(),
                    block: u32::try_from(d.block).unwrap_or(u32::MAX),
                };
                let pick = row_ref.clone();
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
                            w.gx_pick_or_open(pick.clone(), window, cx)
                        }))
                        .into_any_element(),
                );
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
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
            // The neighbour's first edge names its preview row; a node with no edge
            // (a folded centre is filtered out above) selects on the Graph and does
            // nothing in the editor, but never navigates from the panel either way.
            let rel_for_edge = rel.clone();
            let edge_id = hops
                .iter()
                .find(|h| {
                    h.other
                        .note()
                        .is_some_and(|k| k.as_str().eq_ignore_ascii_case(&rel_for_edge))
                })
                .map(|h| h.edge.id.clone());
            host = host.child(
                div()
                    .id(SharedString::from(format!("cn-{i}")))
                    .debug_selector(move || format!("gx-compass-node-{i}"))
                    .absolute()
                    .left(px(w / 2. + n.p[0] - 12.))
                    .top(px(h / 2. - 4. + n.p[1] - 12.))
                    .size(px(24.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |ws, _, window, cx| match &edge_id {
                        Some(id) => ws.gx_pick_or_open(
                            ExpandedRow::Edge {
                                edge: id.clone(),
                                other: rel.clone(),
                            },
                            window,
                            cx,
                        ),
                        None if ws.view == crate::app::View::Graph => {
                            ws.gx_select(Some(rel.clone()), cx)
                        }
                        None => {}
                    })),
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
        let live = (tab == PanelTab::List).then(|| self.gx_live_group(&me, cx));
        let body = if tab == PanelTab::Tensions {
            div()
                .debug_selector(|| "gx-panel-tensions".into())
                .child(self.gx_tensions_body(Some(&me), true, true, cx))
                .into_any_element()
        } else if self.gx_groups_empty(&me, cx) && section.is_none() {
            div().flex().flex_col().pt(px(20.)).gap(px(10.)).text_size(px(13.)).text_color(c(Token::Ink2))
                .children(live)
                .child(div().font_weight(FontWeight(650.)).text_color(c(Token::Ink)).child("No connections yet"))
                .child(div().child("Link a note with [[ or keep writing. Similar notes appear once earlier-note search is on."))
                .into_any_element()
        } else {
            let groups = self.gx_groups(&me, cx);
            div()
                .flex()
                .flex_col()
                .children(live)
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
        let live_subline = self.gx_live_dot().then(|| {
            let n = self.gx.live_hits.len();
            if n == 1 {
                "1 related passage while writing".to_owned()
            } else {
                format!("{n} related passages while writing")
            }
        });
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
                        .when(live_subline.is_some(), |d| {
                            d.child(
                                div().px(px(16.)).pb(px(8.)).child(
                                    div()
                                        .debug_selector(|| "gx-live-subline".into())
                                        .font_family(mono())
                                        .text_size(px(11.))
                                        .text_color(c(Token::Ink3))
                                        .child(live_subline.clone().unwrap_or_default()),
                                ),
                            )
                        })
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

    /// The Esc ladder over the panel (slice A): a compare card, then a preview,
    /// closes before the panel or sheet itself does. True when it closed one layer.
    /// Both close paths below and their callers (desktop Esc, `nav_close_layer` for
    /// the phone sheet and Android Back) inherit it with no new wiring.
    fn gx_esc_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(p) = self.gx.expanded.as_mut()
            && p.compare
        {
            p.compare = false;
            cx.notify();
            return true;
        }
        if self.gx.expanded.take().is_some() {
            cx.notify();
            return true;
        }
        false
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
            if self.gx_esc_preview(cx) {
                return true;
            }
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
            if self.gx_esc_preview(cx) {
                return true;
            }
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

/// Which state the "Similar while you write" group is in (slice D): a pure read of
/// the build's capability, the saved preference, the model phase, whether the
/// similarity index exists yet, and whether hits stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LiveState {
    DesktopOnly,
    Off,
    Consent,
    Downloading,
    Failed(String),
    Indexing,
    Empty,
    Hits,
}

/// The group's state from its inputs. The preference is the same one Settings
/// drives (`delu_sync` prefs, off by default); there is no second switch.
pub(crate) fn live_state(
    cap: crate::delu_sync::capability::MeaningSearch,
    pref_on: bool,
    consent_open: bool,
    phase: &crate::delu_sync::EmbedPhase,
    similar_ready: bool,
    hits: usize,
) -> LiveState {
    use crate::delu_sync::EmbedPhase;
    use crate::delu_sync::capability::MeaningSearch;
    if cap == MeaningSearch::DesktopOnly {
        return LiveState::DesktopOnly;
    }
    if !pref_on {
        return if consent_open {
            LiveState::Consent
        } else {
            LiveState::Off
        };
    }
    match phase {
        EmbedPhase::Downloading => return LiveState::Downloading,
        EmbedPhase::Failed(e) => return LiveState::Failed(e.clone()),
        _ => {}
    }
    if hits > 0 {
        return LiveState::Hits;
    }
    if cap != MeaningSearch::Ready || !similar_ready {
        return LiveState::Indexing;
    }
    LiveState::Empty
}

/// Was this passage pair dismissed ("Not related", slice D)? The stored event is on
/// the derived SimilarTo edge with the passage basis the dismisser computed; the
/// basis matches in either order, because `(query, hit)` and `(hit, query)` name the
/// same pair of passages. A changed passage changes its hash, hence the basis, hence
/// the dismissal lapses — and only that.
pub(crate) fn live_hit_dismissed(
    me: &NoteKey,
    hit_key: &NoteKey,
    query_text: &str,
    hit_text: &str,
    dismissals: &[(delu_graph::EdgeId, String)],
) -> bool {
    let edge = delu_graph::EdgeId::derive(EdgeType::SimilarTo, me.as_str(), hit_key.as_str(), "");
    let (q, h) = (
        delu_graph::content_hash(query_text),
        delu_graph::content_hash(hit_text),
    );
    let now = [
        crate::delu_graph::build::basis(q, h),
        crate::delu_graph::build::basis(h, q),
    ];
    dismissals
        .iter()
        .any(|(e, b)| *e == edge && now.contains(b))
}

impl Workspace {
    /// The ordinal of one editor block (document order), for arming a live query.
    pub(crate) fn gx_live_ordinal(&self, block_id: u64, cx: &gpui::App) -> Option<u32> {
        let ed = self.editor.as_ref()?.read(cx);
        let mut ord = 0_u32;
        let mut found = None;
        ed.core.doc.for_each_block(|b| {
            if b.id.0 == block_id {
                found = Some(ord);
            }
            ord = ord.saturating_add(1);
        });
        found
    }

    /// Arm the live query for the caret paragraph (slice D), called from the reader's
    /// evaluate point: the one edit-driven clock the app already has. O(1) on the
    /// typing path — a hash and one wake replacement. Nothing arms while meaning
    /// search is off, with no note open, or for a paragraph already armed.
    pub(crate) fn gx_live_arm(&mut self, cx: &mut Context<Self>) {
        if !crate::delu_sync::prefs::get().meaning_search {
            return;
        }
        let Some(note) = self.reader.path.clone() else {
            return;
        };
        let Some(ed) = self.editor.as_ref() else {
            return;
        };
        let (ord, text) = {
            let ed = ed.read(cx);
            let id = ed.core.sel.head.block;
            let mut ord = 0_u32;
            let mut found = None;
            ed.core.doc.for_each_block(|b| {
                if b.id == id {
                    found = Some((ord, b.text.plain_text()));
                }
                ord = ord.saturating_add(1);
            });
            match found {
                Some(v) => v,
                None => return,
            }
        };
        let now = crate::delu_reader::clock::now_ms();
        self.gx_live_arm_text(now, LIVE_PAUSE_MS, &note, ord, &text, cx);
    }

    /// Every gate that must hold before a live query is armed, not just before it
    /// runs: the note is on screen, meaning search is on and ready, the window is
    /// focused and no power hold applies. Checking here too means an edit in the
    /// background schedules no wake at all; opening the gates arms the next edit.
    fn gx_live_gate(&self) -> bool {
        use crate::delu_sync::capability::{MeaningSearch, meaning_search};
        if !crate::delu_sync::prefs::get().meaning_search
            || self.view != crate::app::View::Doc
            || self.reader.path.is_none()
            || meaning_search(self) != MeaningSearch::Ready
        {
            return false;
        }
        let sensed = self.reader_sense();
        !(!sensed.focused
            || sensed.low_power == Some(true)
            || (crate::settings::prefs().reader.battery_on_ask && sensed.on_battery == Some(true)))
    }

    /// Arm one paragraph's query for `now + delay_ms`: store it, replace the one
    /// pending wake with a timer for the pause, and report whether anything armed.
    /// A note switch discards the hits (the dot state is per-note). Pref off arms
    /// nothing, ever.
    pub(crate) fn gx_live_arm_text(
        &mut self,
        now_ms: u64,
        delay_ms: u64,
        note_rel: &str,
        block: u32,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.gx_live_gate() || self.reader.path.as_deref() != Some(note_rel) {
            return false;
        }
        let hash = delu_graph::content_hash(text);
        // Never query twice for the same context text (owner, CPU first): the hash
        // of the last paragraph that actually ran gates every later arm.
        if self
            .gx
            .live_queried
            .as_ref()
            .is_some_and(|(n, h)| n == note_rel && *h == hash)
        {
            return false;
        }
        if let Some(for_) = &self.gx.live_for {
            if for_.note_rel == note_rel && for_.hash == hash {
                return false;
            }
            if for_.note_rel != note_rel {
                self.gx.live_hits.clear();
            }
        }
        self.gx.live_for = Some(super::LiveQuery {
            note_rel: note_rel.to_owned(),
            block,
            hash,
            text: text.to_owned(),
            due_ms: now_ms.saturating_add(delay_ms),
            done: false,
            finished: false,
        });
        self.gx.live_wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |w, cx| {
                w.gx_live_evaluate(crate::delu_reader::clock::now_ms(), cx);
            });
        }));
        true
    }

    /// Arm a finished paragraph (the caret left it) with no pause, through the same
    /// gates and the same last-queried hash: only the `finished` flag differs, so a
    /// query already run for these words is still never run twice.
    pub(crate) fn gx_live_arm_finished(
        &mut self,
        now_ms: u64,
        note_rel: &str,
        block: u32,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.gx_live_arm_text(now_ms, 0, note_rel, block, text, cx) {
            if let Some(for_) = &mut self.gx.live_for {
                for_.finished = true;
            }
            true
        } else {
            false
        }
    }

    /// Typing resumed (owner, CPU first): drop a pending pause-armed query outright
    /// and cancel its wake, so nothing runs for stale text and nothing wakes while
    /// the user types. A finished paragraph's query stands (that paragraph is done),
    /// and the settle after this edit re-arms the new text.
    pub(crate) fn gx_live_typing_resumed(&mut self) {
        if self
            .gx
            .live_for
            .as_ref()
            .is_some_and(|f| !f.finished && !f.done)
        {
            self.gx.live_wake = None;
            self.gx_live_drop();
        }
    }

    /// The wake fired (or a test drove the clock): run only when due and not already
    /// done for this hash. Split from the timer so tests drive it with a fake `now`.
    pub(crate) fn gx_live_evaluate(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        let Some(for_) = self.gx.live_for.clone() else {
            return;
        };
        if for_.done || now_ms < for_.due_ms {
            return;
        }
        // The one-shot timer has fired: keep no task handle at rest.
        self.gx.live_wake = None;
        self.gx_live_run(&for_, cx);
    }

    /// Drop the armed query without running it: the next edit re-arms. Nothing
    /// reschedules, so idle stays at zero wake-ups.
    fn gx_live_drop(&mut self) {
        if let Some(for_) = &mut self.gx.live_for {
            for_.done = true;
        }
    }

    /// Run the armed query behind every gate (slice D): the note view, meaning
    /// search ready, window focused, not low-power, not on battery when the reader
    /// pref asks, and a paragraph of at least `LIVE_MIN_WORDS` words. Then query the
    /// retained block table, ground each hit against a fresh parse of its note
    /// (a stale index drops silently), filter the passage-dismissed, cap at five.
    /// No model call exists on this path, so no reader token cap applies.
    fn gx_live_run(&mut self, for_: &super::LiveQuery, cx: &mut Context<Self>) {
        use crate::delu_sync::capability::{MeaningSearch, meaning_search};
        if self.view != crate::app::View::Doc
            || self.reader.path.as_deref() != Some(for_.note_rel.as_str())
            || !crate::delu_sync::prefs::get().meaning_search
            || meaning_search(self) != MeaningSearch::Ready
        {
            self.gx_live_drop();
            return;
        }
        let sensed = self.reader_sense();
        let battery_held =
            crate::settings::prefs().reader.battery_on_ask && sensed.on_battery == Some(true);
        if !sensed.focused || sensed.low_power == Some(true) || battery_held {
            self.gx_live_drop();
            return;
        }
        if for_.text.split_whitespace().count() < LIVE_MIN_WORDS {
            self.gx_live_drop();
            return;
        }
        let Ok(me) = NoteKey::new(&for_.note_rel) else {
            self.gx_live_drop();
            return;
        };
        let raw = self.graph.read(cx).live_query(&for_.text, &for_.note_rel);
        let mut keys: Vec<NoteKey> = Vec::new();
        for h in &raw {
            if !keys.contains(&h.key) {
                keys.push(h.key.clone());
            }
        }
        let key_refs: Vec<&NoteKey> = keys.iter().collect();
        let texts = self.graph.read(cx).live_texts(&key_refs);
        let dismissals = self.graph.update(cx, |g, _cx| g.passage_dismissals());
        let mut hits = Vec::new();
        for h in raw {
            let Some(text) = texts.get(&h.key) else {
                continue;
            };
            let valid = delu_md::parse(text)
                .blocks()
                .iter()
                .any(|b| b.index == h.block as usize && b.range == h.bytes);
            if !valid {
                continue;
            }
            let (Some(ev), Some(hit_text)) = (
                delu_graph::passage_evidence(&h.key, text, &h.bytes, h.block, LIVE_PASSAGE_CHARS),
                text.get(h.bytes.clone()),
            ) else {
                continue;
            };
            if live_hit_dismissed(&me, &h.key, &for_.text, hit_text, &dismissals) {
                continue;
            }
            hits.push(super::LiveHit {
                key: h.key,
                block: h.block,
                bytes: h.bytes,
                score: h.score,
                quote: ev.anchor.exact,
                hit_text: hit_text.to_owned(),
            });
            if hits.len() >= 5 {
                break;
            }
        }
        self.gx.live_hits = hits;
        self.gx.live_queries_run = self.gx.live_queries_run.saturating_add(1);
        self.gx.live_queried = Some((for_.note_rel.clone(), for_.hash));
        self.gx_live_drop();
        cx.notify();
    }

    /// Switch-off cleanup: cancel the wake, empty the hits and the armed query.
    /// Called from `sync_set_meaning_search` when turning off, so the 0 MB state is
    /// also a silent one.
    pub(crate) fn gx_live_clear(&mut self) {
        self.gx.live_wake = None;
        self.gx.live_hits.clear();
        self.gx.live_for = None;
        self.gx.live_queried = None;
    }

    /// The silent signal's condition: hits for the note on screen. A typographic
    /// dot, no badge colour, count-up, toast or sound.
    /// No paragraph-gutter dot alongside: the editor's per-block mark pass paints
    /// range highlights only (`editor/text.rs`), with no gutter slot; adding one is
    /// new paint plumbing on the typing path for a second signal the Links dot
    /// already carries (spec section 1.6 fallback, spike preference 1).
    pub(crate) fn gx_live_dot(&self) -> bool {
        !self.gx.live_hits.is_empty()
            && self
                .gx
                .live_for
                .as_ref()
                .is_some_and(|f| self.reader.path.as_deref() == Some(f.note_rel.as_str()))
    }

    /// "Not related" on a live hit (slice D): log the passage-basis dismissal (the
    /// only write, to `.delu/graph/relations.jsonl`; no note is touched) and drop the
    /// hit. It sticks until a passage changes, which the query-time filter decides.
    pub(crate) fn gx_live_dismiss(&mut self, idx: usize, cx: &mut Context<Self>) {
        let (Some(for_), Some(hit)) = (
            self.gx.live_for.clone(),
            self.gx.live_hits.get(idx).cloned(),
        ) else {
            return;
        };
        let Ok(a) = NoteKey::new(&for_.note_rel) else {
            return;
        };
        let basis_now = crate::delu_graph::build::basis(
            delu_graph::content_hash(&for_.text),
            delu_graph::content_hash(&hit.hit_text),
        );
        match self.graph_dismiss_passage(&a, &hit.key, basis_now, cx) {
            Ok(()) => {
                if self.gx.live_hits.get(idx).is_some_and(|h| h.key == hit.key) {
                    self.gx.live_hits.remove(idx);
                }
            }
            Err(e) => {
                self.gx.toast = Some(UndoToast {
                    text: e.to_string(),
                    edge: None,
                });
                self.gx_toast_timer(cx);
            }
        }
        cx.notify();
    }
}

impl Workspace {
    /// One live hit row (slice D): azure verb and a bar with no number, the other
    /// note's title, its passage quoted word for word, and Open / Not related.
    fn gx_live_hit_row(
        &self,
        i: usize,
        hit: &super::LiveHit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let azure = crate::delu_reader::kinds::style(delu_annot::Kind::Counterpoint)
            .hue()
            .ink;
        let rel = hit.key.as_str().to_owned();
        let title = self
            .entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case(&rel))
            .map(|e| e.title.clone())
            .unwrap_or_else(|| hit.key.title_hint().to_owned());
        let row_ref = ExpandedRow::Live {
            note: rel.clone(),
            block: hit.block,
            basis: delu_graph::content_hash(&hit.hit_text),
        };
        let open_rel = rel.clone();
        let quote = hit.quote.clone();
        let block = hit.block as usize;
        div()
            .id(SharedString::from(format!("gx-live-row-{i}")))
            .debug_selector(move || format!("gx-live-hit-{i}"))
            .flex()
            .flex_col()
            .pb(px(10.))
            .child(
                div()
                    .id(SharedString::from(format!("gx-live-head-{i}")))
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx_pick_or_open(row_ref.clone(), window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .font_family(mono())
                                    .text_size(px(11.))
                                    .font_weight(FontWeight(600.))
                                    .text_color(azure)
                                    .child("Similar passage"),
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
                                            .w(relative(hit.score.clamp(0., 1.)))
                                            .rounded(px(2.))
                                            .bg(c(Token::Ink3)),
                                    ),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .font_family(mono())
                                    .text_size(px(11.))
                                    .text_color(c(Token::Ink3))
                                    .child(format!("\u{b6}{}", hit.block + 1)),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(px(13.))
                            .font_weight(FontWeight(600.))
                            .text_color(c(Token::Ink))
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("gx-live-quote-{i}"))
                            .mt(px(2.))
                            .font_family(serif())
                            .text_size(px(15.))
                            .line_height(px(20.4))
                            .font_weight(prose_weight())
                            .text_color(c(Token::Ink))
                            .child(format!("\u{201c}{}\u{201d}", hit.quote)),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .font_family(mono())
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child(format!(
                                "\u{b6}{} \u{b7} {title} \u{b7} found on this device",
                                hit.block + 1
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .mt(px(8.))
                    .child(
                        btn(SharedString::from(format!("gx-live-open-{i}")), "Open")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .debug_selector(move || format!("gx-live-open-{i}"))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_at_quote(&open_rel, block, &quote, window, cx);
                            })),
                    )
                    .child(
                        btn(SharedString::from(format!("gx-live-no-{i}")), "Not related")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .debug_selector(move || format!("gx-live-no-{i}"))
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx_live_dismiss(i, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The "Similar while you write" group (slice D), pinned at the top of the
    /// Connections list: its designed states (off, consent, downloading, failed,
    /// indexing, empty), or the hits quoted word for word, each with Open and
    /// Not related beneath a bar that carries no number.
    pub(crate) fn gx_live_group(&mut self, me: &str, cx: &mut Context<Self>) -> AnyElement {
        use crate::delu_sync::capability::meaning_search;
        let hits: Vec<super::LiveHit> =
            if self.gx.live_for.as_ref().is_some_and(|f| f.note_rel == me) {
                self.gx.live_hits.clone()
            } else {
                Vec::new()
            };
        let state = live_state(
            meaning_search(self),
            crate::delu_sync::prefs::get().meaning_search,
            self.gx.live_consent,
            &self.sync.embed.clone(),
            self.graph.read(cx).similar_ready(),
            hits.len(),
        );
        let count = match state {
            LiveState::Hits => hits.len(),
            _ => 0,
        };
        // The meta rides its own line under the head: inline after the title it
        // ran past the panel edge at phone and desktop widths (owner, screenshots;
        // `live_group_states` asserts it stays inside at 390 and 1440).
        let mut out: Vec<AnyElement> = vec![
            self.gx_group_head(
                Filter::Similar,
                "Similar while you write",
                false,
                count,
                Some("this paragraph \u{b7} on this device \u{b7} "),
            )
            .into_any_element(),
            div()
                .debug_selector(|| "gx-live-head-meta".into())
                .font_family(mono())
                .text_size(px(11.))
                .text_color(c(Token::Ink3))
                .pb(px(4.))
                .child("this paragraph \u{b7} on this device")
                .into_any_element(),
        ];
        let note = |sel: &'static str, text: String, mono_line: Option<&str>| {
            let mut d = div()
                .debug_selector(move || sel.to_owned())
                .flex()
                .flex_col()
                .gap(px(6.))
                .pb(px(10.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(c(Token::Ink2))
                .child(text);
            if let Some(m) = mono_line {
                d = d.child(
                    div()
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(m.to_owned()),
                );
            }
            d.into_any_element()
        };
        match state {
            LiveState::DesktopOnly => {
                out.push(note(
                    "gx-live-desktop-only",
                    "Similar while you write is in the desktop app. The browser build does not download the search model.".to_owned(),
                    None,
                ));
            }
            LiveState::Off => {
                out.push(
                    div()
                        .debug_selector(|| "gx-live-off".into())
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pb(px(10.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(c(Token::Ink2))
                        .child("Search by meaning is off. While you write, Delu can silently compare this paragraph with your other notes on this device and list the closest passages here \u{2014} quoted, never rewritten.")
                        .child(
                            div()
                                .font_family(mono())
                                .text_size(px(11.))
                                .text_color(c(Token::Ink3))
                                .child("0 MB while off \u{b7} ~1 ms per check at 5,000 notes \u{b7} silent at idle"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .mt(px(2.))
                                .child(
                                    btn("gx-live-turn-on", "Turn on")
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(12.))
                                        .debug_selector(|| "gx-live-turn-on".into())
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.gx.live_consent = true;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                );
            }
            LiveState::Consent => {
                out.push(
                    div()
                        .debug_selector(|| "gx-live-consent".into())
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .mb(px(10.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(c(Token::Rule2))
                        .bg(c(Token::Well))
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(c(Token::Ink2))
                                .child("On this device only. A 30 MB model downloads once and stays here; your paragraphs never leave the device. You can turn this off whenever you like."),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(
                                    btn_primary("gx-live-enable", "Turn on")
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(12.))
                                        .debug_selector(|| "gx-live-enable".into())
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.gx.live_consent = false;
                                            w.sync_set_meaning_search(true, cx);
                                        })),
                                )
                                .child(
                                    btn("gx-live-not-now", "Not now")
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(12.))
                                        .debug_selector(|| "gx-live-not-now".into())
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.gx.live_consent = false;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                );
            }
            LiveState::Downloading => {
                out.push(note(
                    "gx-live-downloading",
                    "Downloading the search model on this device\u{2026}".to_owned(),
                    Some("30 MB once \u{b7} stays here \u{b7} typing never waits"),
                ));
            }
            LiveState::Failed(e) => {
                out.push(
                    div()
                        .debug_selector(|| "gx-live-failed".into())
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pb(px(10.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(c(Token::Ink2))
                        .child(format!("Could not download the search model. {e}"))
                        .child(
                            div().flex().gap(px(6.)).mt(px(2.)).child(
                                btn("gx-live-retry", "Try again")
                                    .h(px(26.))
                                    .px(px(8.))
                                    .text_size(px(12.))
                                    .debug_selector(|| "gx-live-retry".into())
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        w.sync_set_meaning_search(true, cx);
                                    })),
                            ),
                        )
                        .into_any_element(),
                );
            }
            LiveState::Indexing => {
                out.push(note(
                    "gx-live-indexing",
                    "Indexing your notes on this device\u{2026}".to_owned(),
                    Some("sliced across idle moments \u{b7} typing never waits"),
                ));
            }
            LiveState::Empty => {
                out.push(note(
                    "gx-live-empty",
                    "Nothing close yet. Write a paragraph and pause \u{2014} related passages from your own notes will be listed here, word for word.".to_owned(),
                    Some("checked on a pause, never per keystroke \u{b7} nothing shows when nothing is close"),
                ));
            }
            LiveState::Hits => {
                for (i, hit) in hits.iter().enumerate() {
                    let row_ref = ExpandedRow::Live {
                        note: hit.key.as_str().to_owned(),
                        block: hit.block,
                        basis: delu_graph::content_hash(&hit.hit_text),
                    };
                    out.push(self.gx_live_hit_row(i, hit, cx));
                    if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                        out.push(preview);
                    }
                }
            }
        }
        div()
            .debug_selector(|| "gx-live-group".into())
            .flex()
            .flex_col()
            .children(out)
            .into_any_element()
    }
}
