//! The cards of the Connections list (ai-connections §5.1, §5.5): one per connected note,
//! with its line in words, the menu that changes it, the title, a passage and Delu's question.
//! The counts and the groups come from the same list, so they cannot disagree.

use delu_graph::{Card, CardSource, CardWord, ChangeHere, NoteKey, Pick, RelationKey};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;

use super::atoms::{c, mono, sample};
use super::panel::{entry_by_rel, plain_evidence, shown_quote, title_of};
use super::scene::{self, card_bits, word_filter};
use super::{ExpandedRow, PanelFilter, UndoToast};
use crate::app::Workspace;
use crate::delu_graph::outside::outside_place;
use crate::delu_theme::Token;
use crate::design::icon;
use crate::design::menu::{Align, MenuItem, Popover};

/// The groups of the list, in the order it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Tensions,
    Similar,
    Links,
}

impl Group {
    /// Where a connection lives: Tensions if the notes disagree; else Links if the person
    /// linked them or set the relation by hand; else Similar, whatever Delu found.
    pub(crate) fn of(card: &Card) -> Self {
        if card.word() == CardWord::Disagrees {
            Self::Tensions
        } else if is_linked(card) || is_marked(card) {
            Self::Links
        } else {
            Self::Similar
        }
    }
}

fn is_marked(card: &Card) -> bool {
    card.sources()
        .iter()
        .any(|s| matches!(s, CardSource::Marked { .. }))
}

pub(crate) fn is_linked(card: &Card) -> bool {
    card.sources()
        .iter()
        .any(|s| matches!(s, CardSource::Link { .. }))
}

/// Only what the device found: the near-this-paragraph list may take its place.
pub(crate) fn only_similar(card: &Card) -> bool {
    card.sources()
        .iter()
        .all(|s| matches!(s, CardSource::SimilarTopic | CardSource::SameQuestion))
}

/// Whether the shown line types hold this card.
pub(crate) fn in_filter(card: &Card, mask: u16) -> bool {
    scene::line_shown(card_bits(card), mask)
}

/// Whether the list shows the card it has under `group`. A chip shows its group, so a card
/// just marked stays where it stands until the list is read again.
pub(crate) fn shows(group: Group, card: &Card, mask: u16) -> bool {
    match PanelFilter::of_mask(mask) {
        Some(chip) => chip.group().is_none_or(|g| g == group),
        None => in_filter(card, mask),
    }
}

fn word_label(word: CardWord) -> &'static str {
    match word {
        CardWord::Linked => "Linked",
        CardWord::SimilarTopic => "Similar topic",
        CardWord::Agrees => "Agrees",
        CardWord::Disagrees => "Disagrees",
        CardWord::ExpandsOn => "Expands on",
        CardWord::SameQuestion => "Same question",
        _ => "Linked",
    }
}

/// The line button's name, a whole sentence that starts with the word on it (§5.1).
pub(crate) fn said(card: &Card, open: &str, other: &str) -> String {
    let start = match card.word() {
        CardWord::Linked => "Linked with",
        CardWord::SimilarTopic => "Similar topic to",
        CardWord::Agrees => "Agrees with",
        CardWord::Disagrees => "Disagrees with",
        CardWord::ExpandsOn => "Expands on",
        CardWord::SameQuestion => "Same question as",
        _ => "Linked with",
    };
    match card.change() {
        ChangeHere::OnlyInOtherNote(_) => format!("{start} {open}, marked in {other}"),
        ChangeHere::NotOpen(_) if !card.marks_there().is_empty() => {
            format!("{start} {open}, marked in {other}")
        }
        ChangeHere::NotOpen(_) if !card.marks_here().is_empty() => {
            format!("{start} {open}, marked in {open}")
        }
        ChangeHere::CannotChange => format!("{start} {open}"),
        _ => format!("{start} {open}, change"),
    }
}

fn marked_as(ty: delu_graph::EdgeType) -> &'static str {
    match ty {
        delu_graph::EdgeType::Supports => "agreeing",
        delu_graph::EdgeType::PullsAgainst => "disagreeing",
        delu_graph::EdgeType::ExpandsOn => "expanding on",
        _ => "asking the same question",
    }
}

/// A row's words. The last row of a mark or a find names what is left after it (§5.1).
pub(crate) fn row_label(card: &Card, pick: Pick) -> &'static str {
    let left = || {
        if is_linked(card) {
            "Just linked"
        } else if card
            .sources()
            .iter()
            .any(|s| matches!(s, CardSource::SimilarTopic | CardSource::SameQuestion))
        {
            "Just a similar topic"
        } else {
            "Remove from this note"
        }
    };
    match pick {
        Pick::Agrees => "Agrees",
        Pick::Disagrees => "Disagrees",
        Pick::KeepRelation(RelationKey::ExpandsOn) => "Expands on",
        Pick::KeepRelation(_) => "Same question",
        Pick::JustSimilarTopic => "Just a similar topic",
        Pick::JustLinked => "Just linked",
        Pick::RemovedFromThisNote => left(),
        Pick::NotRelated => "Not related",
        _ => "Remove from this note",
    }
}

/// How strongly a row of a card's menu is drawn: the ticked one says what stands, so it is
/// never dimmed with the choices that are off (ai-connections §11).
fn row_strength(enabled: bool, ticked: bool) -> f32 {
    if enabled || ticked { 1. } else { 0.45 }
}

/// The Graph's line for a relation, 22 wide, so the list explains the Graph.
fn line_sample(word: CardWord) -> AnyElement {
    if word == CardWord::Linked {
        return div()
            .w(px(22.))
            .h(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .child(div().w_full().h(px(1.)).bg(c(Token::Rule3)))
            .into_any_element();
    }
    sample(word_filter(word), 22., c(Token::Raised)).into_any_element()
}

fn row_sample(card: &Card, pick: Pick) -> AnyElement {
    let word = match pick {
        Pick::Agrees => CardWord::Agrees,
        Pick::Disagrees => CardWord::Disagrees,
        Pick::KeepRelation(RelationKey::ExpandsOn) => CardWord::ExpandsOn,
        Pick::KeepRelation(_) => CardWord::SameQuestion,
        Pick::NotRelated => return div().w(px(22.)).flex_none().into_any_element(),
        _ if is_linked(card) => CardWord::Linked,
        _ => CardWord::SimilarTopic,
    };
    line_sample(word)
}

fn shut_card_menu(w: &mut Workspace, cx: &mut Context<Workspace>) {
    w.gx.card_menu = None;
    cx.notify();
}

/// Where a card's line is drawn. One card can stand in two places at once, and each
/// has its own menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Spot {
    /// The list of the open note's cards.
    List,
    /// The card over a line of the Graph.
    Line,
    /// The Tensions view.
    Tensions,
}

/// A card's line by its place and its two notes: the Graph shows cards of many open notes.
pub(crate) type CardKey = (Spot, NoteKey, NoteKey);

pub(crate) fn card_key(spot: Spot, card: &Card) -> CardKey {
    (spot, card.open().clone(), card.other().clone())
}

/// The list of one note's connections as it was drawn: what stood in it, and where.
#[derive(Clone, Debug)]
pub(crate) struct DrawnList {
    pub(crate) note: String,
    pub(crate) cards: Rc<Vec<(Group, Card)>>,
    pub(crate) near: Vec<super::LiveHit>,
    pub(crate) tags: Rc<Vec<(String, usize)>>,
    pub(crate) cites: Rc<Vec<crate::delu_graph::core::SharedCite>>,
}

/// One line of a menu's foot: words, and the passage they stand on.
pub(crate) struct FootLine {
    pub(crate) words: String,
    pub(crate) quote: Option<String>,
}

impl Workspace {
    /// Whether the open note can take a mark.
    pub(crate) fn gx_writable(&self) -> bool {
        !(self.reader.read_only || self.tab_follower_read_only())
    }

    /// The cards of one note, asked once per model change.
    pub(crate) fn gx_cards(&self, me: &str, cx: &gpui::App) -> Rc<Vec<Card>> {
        // The open note's read-only state is about that note alone. A follower tab writes
        // nothing at all.
        let writable = if self.reader.path.as_deref() == Some(me) {
            self.gx_writable()
        } else {
            !self.tab_follower_read_only()
        };
        if let Some((w, v)) = self.gx.memo.borrow().cards.get(me)
            && *w == writable
        {
            return v.clone();
        }
        let v = Rc::new(self.graph.read(cx).cards(me, writable));
        self.gx
            .memo
            .borrow_mut()
            .cards
            .insert(me.to_owned(), (writable, v.clone()));
        v
    }

    /// Keeps the list as it was last drawn, from a press on it or something opened in it.
    pub(crate) fn gx_keep_list(&mut self) {
        if self.gx.kept.is_none() {
            self.gx.kept = self.gx.drawn.clone();
        }
    }

    /// The list of `me` that must stay as it was drawn: a press is down on it, a menu or a card
    /// is open in it, or the message of a pick is up.
    pub(crate) fn gx_kept(&self, me: &str) -> Option<&DrawnList> {
        let kept = self.gx.kept.as_ref().filter(|k| k.note == me)?;
        let listed = |other: &str| {
            kept.cards
                .iter()
                .any(|(_, card)| card.other().as_str() == other)
        };
        let menu = || {
            self.gx
                .card_menu
                .as_ref()
                .is_some_and(|(spot, open, other)| {
                    *spot == Spot::List && open.as_str() == me && listed(other.as_str())
                })
        };
        // The Graph's list opens no card in place; one left open beside the note is not in it.
        let opened = || {
            self.view != crate::app::View::Graph
                && self.gx.expanded.as_ref().is_some_and(|p| match &p.row {
                    ExpandedRow::Live { note, block, basis } => kept.near.iter().any(|h| {
                        h.key.as_str() == note
                            && h.block == *block
                            && delu_graph::content_hash(&h.hit_text) == *basis
                    }),
                    row => self.gx_row_rel(row).is_some_and(|rel| listed(&rel)),
                })
        };
        (self.gx.list_pressed || self.gx.toast.is_some() || menu() || opened()).then_some(kept)
    }

    /// The cards the list shows, grouped, in the order it shows them: a similar note that
    /// stands near the paragraph is there and not twice. While the list is kept
    /// ([`Self::gx_kept`]) no card joins, leaves or grows. After a pick each keeps its group and
    /// place, and says what it is now.
    pub(crate) fn gx_listed(&self, me: &str, cx: &gpui::App) -> Vec<(Group, Card)> {
        #[cfg(test)]
        self.gx.listed.set(self.gx.listed.get() + 1);
        let cards = self.gx_cards(me, cx);
        if let Some(kept) = self.gx_kept(me) {
            if self.gx.toast.is_none() {
                return kept.cards.to_vec();
            }
            return kept
                .cards
                .iter()
                .filter_map(|(group, was)| {
                    let card = cards.iter().find(|card| card.other() == was.other())?;
                    Some((*group, card.clone()))
                })
                .collect();
        }
        let near: Vec<NoteKey> = self
            .gx_near_hits(me, cx)
            .iter()
            .map(|h| h.key.clone())
            .collect();
        cards
            .iter()
            .filter(|card| !(only_similar(card) && near.contains(card.other())))
            .map(|card| (Group::of(card), card.clone()))
            .collect()
    }

    /// The note's title: the library's, else its file's name.
    pub(crate) fn gx_note_title(&self, key: &NoteKey, cx: &gpui::App) -> String {
        entry_by_rel(&self.entries, self.working_top().as_deref(), key.as_str())
            .map(|e| e.title.clone())
            .or_else(|| {
                let me = self.reader.path.clone()?;
                self.gx_connections(&me, cx)
                    .iter()
                    .flat_map(|(_, h)| h.iter())
                    .find(|h| h.other.note() == Some(key))
                    .map(title_of)
            })
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| key.title_hint().to_owned())
    }

    /// The line between the open note and the card's note that a preview opens on: the
    /// strongest one.
    pub(crate) fn gx_card_row(&self, card: &Card, cx: &gpui::App) -> Option<ExpandedRow> {
        // A link's preview opens at the line that makes it.
        if is_linked(card)
            && card.find().is_none()
            && let Some(line) = self
                .gx_link_entries(card.open().as_str(), cx)
                .into_iter()
                .find(|e| e.rel == card.other().as_str())
                .and_then(|e| e.lines.into_iter().next())
        {
            return Some(line.pick);
        }
        let conns = self.gx_connections(card.open().as_str(), cx);
        let edge = card.find().map(|f| f.edge().clone());
        conns
            .iter()
            .flat_map(|(ty, hops)| hops.iter().map(move |h| (*ty, h)))
            .filter(|(_, h)| h.other.note() == Some(card.other()))
            .min_by_key(|(ty, h)| (edge.as_ref() != Some(&h.edge.id), scene::rank(*ty)))
            .map(|(_, h)| ExpandedRow::Edge {
                edge: h.edge.id.clone(),
                other: card.other().as_str().to_owned(),
            })
    }

    /// The other note's passage on a card: the one a find stands on, the one alike, or
    /// the note's opening.
    fn gx_card_passage(&self, card: &Card, row: Option<&ExpandedRow>, cx: &gpui::App) -> String {
        let other = card.other();
        if let Some(e) = card
            .find()
            .and_then(|f| f.passages().iter().find(|e| &e.note == other))
        {
            return plain_evidence(&shown_quote(&e.anchor.exact, e.cut));
        }
        if only_similar(card)
            && let Some(ExpandedRow::Edge { edge, .. }) = row
            && let Some(q) = self.gx_why(edge, cx).iter().find(|q| &q.note == other)
        {
            return plain_evidence(&shown_quote(&q.exact, q.cut));
        }
        if let Some(v) = self.gx.memo.borrow().openings.get(other.as_str()) {
            return v.clone();
        }
        let v = plain_evidence(&self.gx_opening(other.as_str(), cx));
        self.gx
            .memo
            .borrow_mut()
            .openings
            .insert(other.as_str().to_owned(), v.clone());
        v
    }

    /// The opening of the note at `rel`, read in its own main folder when that is another one than
    /// the Graph's.
    fn gx_opening(&self, rel: &str, cx: &gpui::App) -> String {
        if outside_place(rel).is_none() {
            return self.graph.read(cx).opening(rel);
        }
        super::panel::entry_by_rel(&self.entries, self.working_top().as_deref(), rel)
            .and_then(|e| Some((self.store.top_path(&e.top)?, &e.meta.rel)))
            .map_or_else(String::new, |(root, rel)| {
                crate::delu_graph::model::opening_at(&root, rel)
            })
    }

    /// Where a card's relation comes from, said at the foot of its menu (§5.5). A mark of
    /// the person's own in the open note needs no line.
    pub(crate) fn gx_card_foot(&self, card: &Card, cx: &gpui::App) -> Vec<FootLine> {
        let mut out = self.gx_card_source(card, cx);
        // Neither note is open: say which one to open before anything can be written.
        if let ChangeHere::NotOpen(to) = card.change()
            && card.marks_here().is_empty()
            && card.marks_there().is_empty()
        {
            out.push(FootLine {
                words: format!("Open {} to change it.", self.gx_note_title(to, cx)),
                quote: None,
            });
        }
        out
    }

    fn gx_card_source(&self, card: &Card, cx: &gpui::App) -> Vec<FootLine> {
        let line = |words: String| FootLine { words, quote: None };
        let here = card.marks_here();
        let there = card.marks_there();
        let other = self.gx_note_title(card.other(), cx);
        // The card of a note that is not open: no word here may be "this note".
        let not_open = match card.change() {
            ChangeHere::NotOpen(to) => Some((self.gx_note_title(card.open(), cx), to)),
            _ => None,
        };
        if let Some((mine, _)) = &not_open {
            let marked = match (here.is_empty(), there.is_empty()) {
                (false, false) => Some(format!(
                    "Marked in {mine} and in {other}. You can only change it in those notes."
                )),
                (false, true) => Some(format!(
                    "Marked in {mine}. You can only change it in that note."
                )),
                (true, false) => Some(format!(
                    "Marked in {other}. You can only change it in that note."
                )),
                (true, true) => None,
            };
            if let Some(words) = marked {
                return vec![line(words)];
            }
        }
        if let Some(theirs) = there.first() {
            return vec![line(match here.first() {
                None => format!("Marked in {other}. You can only change it in that note."),
                Some(mine) if mine.ty() == theirs.ty() => format!("Also marked in {other}."),
                Some(mine) => format!(
                    "Marked as {} in this note, as {} in {other}.",
                    marked_as(mine.ty()),
                    marked_as(theirs.ty())
                ),
            })];
        }
        if !here.is_empty() {
            return Vec::new();
        }
        if let Some(f) = card.find() {
            let mut out = vec![line("Found by Delu".into())];
            out.extend(f.passages().iter().take(2).map(|e| FootLine {
                words: String::new(),
                quote: Some(plain_evidence(&shown_quote(&e.anchor.exact, e.cut))),
            }));
            return out;
        }
        if is_linked(card) {
            let me = card.open().as_str();
            let entries = self.gx_link_entries(me, cx);
            let lines = entries
                .iter()
                .find(|e| e.rel == card.other().as_str())
                .map_or(&[][..], |e| &e.lines[..]);
            let from_other =
                |l: &super::panel::LinkLine| matches!(l.pick, ExpandedRow::Linked { .. });
            let outgoing = card
                .sources()
                .iter()
                .any(|s| matches!(s, CardSource::Link { from, .. } if from == card.open()));
            let incoming = card
                .sources()
                .iter()
                .any(|s| matches!(s, CardSource::Link { from, .. } if from == card.other()));
            // The whole sentence: a line not yet indexed is only the link itself.
            let sentence = |note: &str, text: &str| {
                let whole = self.graph.read(cx).sentence_with(note, text);
                plain_evidence(whole.as_deref().unwrap_or(text))
            };
            let mut out = Vec::new();
            if outgoing {
                out.push(FootLine {
                    words: match &not_open {
                        Some((mine, _)) => format!("Linked in {mine}"),
                        None => "Linked in this note".into(),
                    },
                    quote: lines
                        .iter()
                        .find(|l| !from_other(l))
                        .map(|l| sentence(me, &l.text)),
                });
            }
            if incoming {
                out.push(FootLine {
                    words: format!("Linked in {other}"),
                    quote: lines
                        .iter()
                        .find(|l| from_other(l))
                        .or_else(|| lines.get(usize::from(outgoing)))
                        .map(|l| sentence(card.other().as_str(), &l.text)),
                });
            }
            return out;
        }
        vec![line("Found on this device, no AI".into())]
    }

    /// One card: the line in words, the title that opens the note, the passage and Delu's
    /// question.
    pub(crate) fn gx_note_card(
        &mut self,
        card: &Card,
        at: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let other = card.other().clone();
        let slug = other.as_str().to_owned();
        let title = self.gx_note_title(&other, cx);
        let row = self.gx_card_row(card, cx);
        let passage = self.gx_card_passage(card, row.as_ref(), cx);
        let touch = crate::delu_mobile::touch_targets();
        let note_rel = other.as_str().to_owned();
        let place = outside_place(other.as_str());
        let line = self.gx_card_line(card, Spot::List, window, cx);
        let light = self.gx_light(card, window);
        let mut body = div()
            .id(SharedString::from(format!("cb-{slug}")))
            .debug_selector({
                let slug = slug.clone();
                move || format!("gx-card-body-{slug}")
            })
            .flex()
            .flex_col();
        if !passage.is_empty() {
            body = body.child(
                super::panel::clamped(passage, 3)
                    .mt(px(2.))
                    .font_family(super::panel::serif())
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .text_color(c(Token::Ink2)),
            );
        }
        if let Some(q) = card.question() {
            body = body.child(
                div()
                    .debug_selector({
                        let slug = slug.clone();
                        move || format!("gx-card-ask-{slug}")
                    })
                    .mt(px(6.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(c(Token::Ink))
                    .child(q.as_str().to_owned()),
            );
        }
        if let Some(pick) = row.clone() {
            body = body.cursor_pointer().on_click(
                cx.listener(move |w, _, window, cx| w.gx_pick_or_open(pick.clone(), window, cx)),
            );
        }
        let out = div()
            .id(SharedString::from(format!("nc-{slug}")))
            .debug_selector({
                let slug = slug.clone();
                move || format!("gx-card-{slug}")
            })
            .role(Role::Group)
            .aria_label(SharedString::from(title.clone()))
            .flex()
            .flex_col()
            .pb(px(12.))
            // lit where it stands; the padding is taken back, so nothing moves
            .when(light > 0., |d| {
                d.mx(px(-6.))
                    .px(px(6.))
                    .rounded(px(8.))
                    .bg(c(Token::Paper3).opacity(light))
                    .child(div().absolute().debug_selector(|| "gx-card-lit".into()))
            })
            .child(line)
            .child(crate::design::focus::focusable(
                div()
                    .id(SharedString::from(format!("ct-{slug}")))
                    .debug_selector({
                        let slug = slug.clone();
                        move || format!("gx-card-title-{slug}")
                    })
                    .min_h(px(if touch { 48. } else { 20. }))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .role(Role::Link)
                    .text_size(px(13.5))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink))
                    .hover(|s| s.underline())
                    .child(div().min_w_0().child(title))
                    .on_click(
                        cx.listener(move |w, _, window, cx| w.gx_open_note(&note_rel, window, cx)),
                    ),
                4.,
            ))
            // a note of another main folder names it under its title
            .children(place.map(|place| {
                div()
                    .debug_selector(|| "gx-card-place".into())
                    .font_family(mono())
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(c(Token::Ink3))
                    .truncate()
                    .child(place)
            }))
            // the preview's tap target, named by its place in its group
            .child(div().debug_selector(move || at).child(if row.is_some() {
                crate::design::focus::focusable(body, 6.).into_any_element()
            } else {
                body.into_any_element()
            }));
        out.into_any_element()
    }

    /// A card's line in words, which opens its menu: the same button in the list, on a
    /// Graph tension and on the card of a Graph line.
    pub(crate) fn gx_card_line(
        &mut self,
        card: &Card,
        spot: Spot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = card_key(spot, card);
        let slug = card.other().as_str().to_owned();
        let title = self.gx_note_title(card.other(), cx);
        let open_title = self.gx_note_title(card.open(), cx);
        let touch = crate::delu_mobile::touch_targets();
        let menu_open = self.gx.card_menu.as_ref() == Some(&at);
        let focus = self
            .gx
            .card_focus
            .entry(at.clone())
            // a tab stop of its own: `tab_index` does nothing to a handle it is given
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let ringed = focus.is_focused(window) && crate::design::focus::visible();
        let anchors = self.gx.card_anchors.clone();
        let anchor_key = at.clone();
        let mut line = div()
            .id(SharedString::from(format!(
                "cl-{}-{slug}",
                card.open().as_str()
            )))
            .debug_selector({
                let slug = slug.clone();
                move || match spot {
                    Spot::Line => format!("gx-peek-line-{slug}"),
                    Spot::List | Spot::Tensions => format!("gx-card-line-{slug}"),
                }
            })
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(if touch { 48. } else { 28. }))
            .px(px(8.))
            .mx(px(-8.))
            .rounded(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight(600.))
            .text_color(c(Token::Ink2))
            .role(Role::Button)
            .aria_label(SharedString::from(said(card, &open_title, &title)))
            .child(line_sample(card.word()))
            .child(word_label(card.word()));
        // A note that cannot be changed: the words, with no arrow and no menu.
        if !matches!(card.change(), ChangeHere::CannotChange) {
            let (pick_card, key_card) = (at.clone(), at.clone());
            line = line
                .track_focus(&focus)
                .key_context("Button")
                .cursor_pointer()
                .hover(|s| s.bg(c(Token::Paper3)))
                .when(menu_open, |d| d.bg(c(Token::Paper3)))
                .when(ringed, |d| d.child(crate::design::focus::ring(6.)))
                .child(icon("chevron-down", 10., c(Token::Ink3)))
                .child(
                    canvas(
                        move |b, _, _| {
                            anchors.borrow_mut().insert(anchor_key.clone(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    cx.stop_propagation();
                    w.gx_toggle_card_menu(&pick_card, cx);
                }))
                .on_key_down(cx.listener(move |w, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "enter" | "space" => {
                            crate::app::press_took(cx, window, crate::app::PressTook::Once);
                            crate::design::focus::eat_key_up();
                            w.gx_toggle_card_menu(&key_card, cx);
                        }
                        "down" => w.gx_card_step(&key_card, 1, window, cx),
                        "up" => w.gx_card_step(&key_card, -1, window, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }));
        }
        div()
            .flex()
            .child(line)
            .when(menu_open, |d| d.child(self.gx_card_menu(card, &at, cx)))
            .into_any_element()
    }

    /// The card of a line or a tension between `a` and `b`, seen from the open note when it
    /// is one of them. No other note is written: with neither open, the card only says
    /// which to open.
    pub(crate) fn gx_card_between(&self, a: &str, b: &str, cx: &gpui::App) -> Option<Card> {
        let open = self.current.as_ref().and(self.reader.path.as_deref());
        if open == Some(a) {
            return self.gx_card_with(a, b, cx);
        }
        if open == Some(b) {
            return self.gx_card_with(b, a, cx);
        }
        let (x, y) = if self.gx.selected.as_deref() == Some(b) {
            (b, a)
        } else {
            (a, b)
        };
        self.gx_card_with(x, y, cx).map(Card::not_open)
    }

    /// The card of the note at `me` for its connection with `other`.
    pub(crate) fn gx_card_with(&self, me: &str, other: &str, cx: &gpui::App) -> Option<Card> {
        self.gx_cards(me, cx)
            .iter()
            .find(|card| card.other().as_str() == other)
            .cloned()
    }

    /// The menu under a card's line: the choices, and where the relation comes from.
    fn gx_card_menu(&mut self, card: &Card, at: &CardKey, cx: &mut Context<Self>) -> AnyElement {
        let touch = crate::delu_mobile::touch_targets();
        let picks = card.picks();
        let foot = self.gx_card_foot(card, cx);
        // The note that `Open that note` opens, and why a row is off.
        let target = match card.change() {
            ChangeHere::NotOpen(to) => to,
            _ => card.other(),
        };
        let target_title = self.gx_note_title(target, cx);
        let why_off = if card.marks_here().is_empty() && card.marks_there().is_empty() {
            format!("unavailable: open {target_title} to change it")
        } else {
            format!("unavailable: marked in {target_title}")
        };
        let described = foot
            .iter()
            .map(|l| {
                format!("{} {}", l.words, l.quote.clone().unwrap_or_default())
                    .trim()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join(" ");
        let anchor = self.gx.card_anchors.borrow().get(at).copied();
        let menu_h = (picks.rows().len() + usize::from(picks.open_other())) as f32
            * if touch { 48. } else { 32. }
            + if foot.is_empty() { 10. } else { 90. };
        let mut menu = Popover::new("card-menu")
            .menu()
            .w(px(264.))
            .dismiss(&[anchor], crate::docmenu::on_ws(cx, shut_card_menu))
            .keyboard(crate::docmenu::on_ws(cx, shut_card_menu))
            .aria_label(SharedString::from(format!(
                "How the two notes relate. {described}"
            )));
        for (i, row) in picks.rows().iter().enumerate() {
            let (pick, enabled) = (row.pick(), row.is_enabled());
            let label = row_label(card, pick);
            let mut item = MenuItem::new(SharedString::from(format!("card-pick-{i}")))
                .debug_selector(move || format!("gx-pick-{i}"))
                .leading(row_sample(card, pick))
                .label(label)
                .checked(row.is_ticked())
                .role(Role::MenuItemRadio)
                .when(touch, |d| d.min_h(px(48.)));
            item = if enabled {
                let chosen = card.clone();
                item.on_click(
                    cx.listener(move |w, _, window, cx| w.gx_pick(&chosen, pick, window, cx)),
                )
            } else {
                // Reached by the keyboard and said aloud, but it does nothing.
                item.opacity(row_strength(false, row.is_ticked()))
                    .aria_label(SharedString::from(format!("{label}, {why_off}")))
            };
            menu = menu.child(item);
        }
        if picks.open_other() {
            let rel = target.as_str().to_owned();
            menu = menu.child(
                MenuItem::new("card-open-other")
                    .debug_selector(|| "gx-open-that-note".into())
                    .leading(div().w(px(22.)).flex_none())
                    .label("Open that note")
                    .when(touch, |d| d.min_h(px(48.)))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx.card_menu = None;
                        w.gx_open_note(&rel, window, cx);
                    })),
            );
        }
        if !foot.is_empty() {
            menu = menu.child(
                div()
                    .debug_selector(|| "gx-card-foot".into())
                    .mt(px(4.))
                    .mx(px(8.))
                    .pt(px(6.))
                    .pb(px(4.))
                    .border_t_1()
                    .border_color(c(Token::Rule))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(c(Token::Ink3))
                    .children(foot.into_iter().map(|l| {
                        div()
                            .flex()
                            .flex_col()
                            .when(!l.words.is_empty(), |d| d.child(l.words))
                            .when_some(l.quote, |d, q| {
                                d.child(
                                    super::panel::clamped(format!("\u{201c}{q}\u{201d}"), 2)
                                        .font_family(super::panel::serif())
                                        .text_size(px(13.)),
                                )
                            })
                    })),
            );
        }
        let (pos, corner) = match anchor {
            Some(b) => crate::design::menu::hang(b, Align::Start, Some(menu_h)),
            None => (point(px(0.), px(0.)), Anchor::TopLeft),
        };
        deferred(anchored().anchor(corner).position(pos).child(menu))
            .with_priority(2)
            .into_any_element()
    }

    pub(crate) fn gx_toggle_card_menu(&mut self, at: &CardKey, cx: &mut Context<Self>) {
        let open = self.gx.card_menu.as_ref() == Some(at);
        self.gx.card_menu = (!open).then(|| at.clone());
        self.gx_keep_list();
        cx.notify();
    }

    /// ↑ ↓ from a card's line to the next one's.
    fn gx_card_step(
        &mut self,
        from: &CardKey,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order: Vec<NoteKey> = self.gx_visible_order(from.1.as_str(), cx);
        let Some(at) = order.iter().position(|k| k == &from.2) else {
            return;
        };
        if let Some(next) = at
            .checked_add_signed(by)
            .and_then(|i| order.get(i))
            .and_then(|k| self.gx.card_focus.get(&(from.0, from.1.clone(), k.clone())))
        {
            window.focus(next, cx);
        }
    }

    /// The cards on screen, top to bottom.
    pub(crate) fn gx_visible_order(&self, me: &str, cx: &gpui::App) -> Vec<NoteKey> {
        let mask = self.gx.mask;
        let listed = self.gx_listed(me, cx);
        [Group::Tensions, Group::Similar, Group::Links]
            .into_iter()
            .flat_map(|g| {
                listed
                    .iter()
                    .filter(move |(at, card)| *at == g && shows(*at, card, mask))
                    .map(|(_, card)| card.other().clone())
            })
            .collect()
    }

    /// One choice of a card's menu: done at once, with one message and its Undo.
    pub(crate) fn gx_pick(
        &mut self,
        card: &Card,
        pick: Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let order = self.gx_visible_order(card.open().as_str(), cx);
        self.gx.card_menu = None;
        let toast = match self.graph_pick(card, pick, window, cx) {
            Ok(done) => {
                crate::delu_face::play(crate::delu_face::Moment::Wiggle, cx);
                UndoToast {
                    text: done.message.to_owned(),
                    pick: Some(Rc::new(done)),
                    retry: None,
                }
            }
            Err(e) => UndoToast {
                text: e.to_string(),
                pick: None,
                retry: Some(Rc::new((card.clone(), pick))),
            },
        };
        self.gx.toast = Some(toast);
        // What is on screen keeps its place until the message goes.
        self.gx_keep_list();
        self.gx_toast_timer(cx);
        // The keyboard stays on the card's line; after Not related it goes to the next
        // card's, else the one before.
        let target = if pick == Pick::NotRelated {
            order.iter().position(|k| k == card.other()).and_then(|at| {
                order
                    .get(at + 1)
                    .or_else(|| at.checked_sub(1).and_then(|i| order.get(i)))
                    .cloned()
            })
        } else {
            Some(card.other().clone())
        };
        let open = card.open().clone();
        if let Some(h) =
            target.and_then(|k| self.gx.card_focus.get(&(Spot::List, open, k)).cloned())
        {
            window.focus(&h, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod strength_tests {
    #[test]
    fn the_ticked_choice_is_at_full_strength_even_when_it_cannot_be_pressed() {
        assert_eq!(super::row_strength(false, true), 1.);
        assert!(super::row_strength(false, false) < 1.);
        assert_eq!(super::row_strength(true, false), 1.);
    }
}
