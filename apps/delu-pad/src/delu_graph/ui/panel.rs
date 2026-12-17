//! The Connections panel (spec 6.2; gallery redesign, 15 Dec 2026): the typed relationships of one note as one
//! filtered list in group order — Tensions (with an in-panel compare), Near this paragraph, Elsewhere in
//! this note, Related and Links — each row previewing in place, with Show in graph as the exit to
//! the whole-library Graph page (the panel's mini-graph is gone). Proposal Confirm, Not related and Undo too.

use delu_graph::{EdgeType, Endpoint, Hop, NoteKey, Status};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;

use super::atoms::{btn, btn_primary, c, icon_btn, kbd_s, mono, num, sample};
use super::compass;
use super::scene::Filter;
use super::{
    ExpandedRow, PanelCounts, PanelFilter, PanelPreview, UndoToast, day_month, panel_chip_of,
};
use crate::app::Workspace;
use crate::delu_graph::core::ProposalCard;
use crate::delu_theme::Token;
use crate::design::icon;
use crate::ui::TipExt;

/// The Connections panel's default width (owner, 15 Dec 2026: wider than the first 340, so the
/// chips, a card's heading with its "proposed · …" meta and its buttons sit comfortably).
/// Dragging the panel's left edge sets the width between [`PANEL_MIN_W`] and [`PANEL_MAX_W`];
/// double-clicking the edge (or Home on its keyboard handle) returns here.
pub(crate) const PANEL_DEFAULT_W: f32 = 380.;
pub(crate) const PANEL_MIN_W: f32 = 300.;
pub(crate) const PANEL_MAX_W: f32 = 560.;

/// The room the note pane keeps beside the panel column. Narrower than the minimum panel plus
/// this room, the panel is the sheet, as on a phone (B2-12); between, the panel shrinks before
/// the note's measure does.
pub(crate) const PANEL_MIN_CONTENT: f32 = 560.;

/// The writing pause (slice D): the live query runs 1.5 s after the caret paragraph
/// last changed, and only then. Never per keystroke, never at idle (spec §1.6).
pub(crate) const LIVE_PAUSE_MS: u64 = 1_500;

// No word minimum for a live query (owner, 15 Dec 2026, as for reads): a short paragraph is
// queried like any other, and the passage floor (the engine's `passage_min_cosine`, 0.50 —
// measured on the static model: true matches 0.51-0.71, unrelated passages up to 0.44) is
// the only gate on what comes back. Only an empty paragraph has nothing to compare.

/// How much of a hit block is quoted, as `passage_evidence` in the engine cuts it.
const LIVE_PASSAGE_CHARS: usize = 240;

/// What a picked passage card's Open does: open the note, or open it at the
/// hit passage (the near-this-paragraph hits carry their verbatim quote).
pub(crate) enum PassageOpen {
    Note(String),
    AtQuote {
        rel: String,
        block: usize,
        quote: String,
    },
}

fn serif() -> &'static str {
    "Newsreader"
}

fn prose_weight() -> FontWeight {
    FontWeight(if crate::theme::dark() { 370. } else { 400. })
}

/// "This note" / "Theirs" over a serif quote (.who + .q).
pub(crate) fn quote(who: &str, text: &str, lines: usize) -> Div {
    // An old record may carry no passage (a hand-written relation, say): a label
    // over nothing reads broken, so the whole block goes (owner, 15 Dec 2026).
    if plain_evidence(text).trim().is_empty() {
        return div();
    }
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
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .font_family(serif())
                .text_size(px(15.))
                .line_height(px(20.4))
                .font_weight(prose_weight())
                .text_color(c(Token::Ink))
                .line_clamp(lines)
                .text_ellipsis()
                .child(plain_evidence(text)),
        )
}

/// A quote as shown: verbatim, with an ellipsis where the passage was cut at the
/// cap, so an excerpt never reads as a whole passage. Display only — a preview's
/// needle (what Open selects) always stays the verbatim quote.
pub(crate) fn shown_quote(quote: &str, cut: bool) -> String {
    if cut && !quote.ends_with('\u{2026}') {
        format!("{quote}\u{2026}")
    } else {
        quote.to_owned()
    }
}

/// Evidence as shown: stored quotes are exact source slices, Markdown included
/// (links, emphasis, bullets, callouts, headings); the panel shows the words only,
/// one readable passage (lines joined, runs of space collapsed). Display only — a
/// preview's needle stays verbatim (see `shown_quote`). Unbalanced brackets and
/// unpaired emphasis are left as written.
pub(crate) fn plain_evidence(text: &str) -> String {
    let mut joined = String::with_capacity(text.len());
    for line in text.lines() {
        let mut s = line.trim_start();
        // A table separator line (`|---|---|`) is structure, not words.
        if s.starts_with('|')
            && s.contains('-')
            && s.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
        {
            continue;
        }
        while let Some(rest) = s.strip_prefix('>') {
            s = rest.trim_start();
        }
        if s.starts_with('#') {
            s = s.trim_start_matches('#').trim_start();
        }
        // A callout tag (`> [!NOTE]`) names the box, not the passage.
        if let Some(rest) = s.strip_prefix("[!")
            && let Some(end) = rest.find(']')
        {
            s = rest[end + 1..].trim_start();
        }
        for marker in ["- ", "* ", "+ "] {
            if let Some(rest) = s.strip_prefix(marker) {
                s = rest;
                break;
            }
        }
        // A numbered list marker (`12. `) is structure too.
        let digits: usize = s.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0
            && let Some(rest) = s[digits..].strip_prefix(". ")
        {
            s = rest;
        }
        if s.starts_with('|') {
            // Table cells read as words in a row.
            let cells: String = s.chars().map(|c| if c == '|' { ' ' } else { c }).collect();
            s = cells.trim_start();
            if !joined.is_empty() && !s.is_empty() {
                joined.push(' ');
            }
            joined.push_str(s);
            continue;
        }
        if !joined.is_empty() && !s.is_empty() {
            joined.push(' ');
        }
        joined.push_str(s);
    }
    let stripped = plain_inline(&joined);
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The inline half of [`plain_evidence`]: links show their words, paired emphasis
/// and code ticks show their text. Unpaired markers stay as written.
fn plain_inline(text: &str) -> String {
    fn paired<'a>(rest: &'a str, token: &str) -> Option<(&'a str, &'a str)> {
        let tail = rest.strip_prefix(token)?;
        let end = tail.find(token)?;
        Some((&tail[..end], &tail[end + token.len()..]))
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        // Paired emphasis and code: `**bold**`, `__bold__`, `~~gone~~`, `` `code` ``.
        let mut handled = false;
        for token in ["**", "__", "~~"] {
            if let Some((inner, tail)) = paired(rest, token) {
                out.push_str(&plain_inline(inner));
                rest = tail;
                handled = true;
                break;
            }
        }
        if handled {
            continue;
        }
        if let Some(tail) = rest.strip_prefix('`') {
            let ticks = 1 + tail.chars().take_while(|c| *c == '`').count();
            let token: String = "`".repeat(ticks);
            if let Some((inner, tail)) = paired(rest, &token) {
                out.push_str(inner);
                rest = tail;
                continue;
            }
        }
        // Single `*italic*`: paired only, never a stray multiplication star
        // (`2 * 3` keeps its star, and an unclosed `**` stays as written).
        if rest.starts_with('*')
            && !rest.starts_with("**")
            && let Some((inner, tail)) = paired(rest, "*")
            && !inner.is_empty()
            && inner.trim() == inner
        {
            out.push_str(&plain_inline(inner));
            rest = tail;
            continue;
        }
        // `_italic_` only at word edges, so snake_case keeps its underscores.
        if rest.starts_with('_')
            && out.chars().next_back().is_none_or(|c| !c.is_alphanumeric())
            && let Some((inner, tail)) = paired(rest, "_")
            && tail.chars().next().is_none_or(|c| !c.is_alphanumeric())
        {
            out.push_str(&plain_inline(inner));
            rest = tail;
            continue;
        }
        // An embed/image marker belongs to the link it introduces, not the words.
        let link_at = if let Some(tail) = rest.strip_prefix("![[") {
            Some(("![[", tail, true))
        } else if let Some(tail) = rest.strip_prefix("![") {
            Some(("![", tail, false))
        } else if let Some(tail) = rest.strip_prefix("[[") {
            Some(("[[", tail, true))
        } else {
            rest.strip_prefix('[').map(|tail| ("[", tail, false))
        };
        let Some((prefix, tail, wiki)) = link_at else {
            let c = rest.chars().next().expect("non-empty");
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        };
        if wiki {
            match tail.find("]]") {
                Some(end) => {
                    let inner = &tail[..end];
                    let (_, label) = inner.split_once('|').unwrap_or((inner, inner));
                    out.push_str(label);
                    rest = &tail[end + 2..];
                }
                None => {
                    out.push_str(prefix);
                    rest = tail;
                }
            }
        } else {
            match (tail.find("]("), tail.find(')')) {
                (Some(mid), Some(end)) if end >= mid + 2 => {
                    out.push_str(&tail[..mid]);
                    rest = &tail[end + 1..];
                }
                _ => {
                    out.push_str(prefix);
                    rest = tail;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod plain_evidence_tests {
    use super::plain_evidence;

    #[test]
    fn links_show_their_words_only() {
        assert_eq!(
            plain_evidence("See [The Lisbon trip](../../Projects/The%20Lisbon%20trip.md) now"),
            "See The Lisbon trip now"
        );
        assert_eq!(plain_evidence("a [[Ines|Inês]] b"), "a Inês b");
        assert_eq!(plain_evidence("a [[Ines]] b"), "a Ines b");
        assert_eq!(plain_evidence("![alt text](img.png)"), "alt text");
        assert_eq!(plain_evidence("![[Ines]]"), "Ines");
        assert_eq!(plain_evidence("plain words only"), "plain words only");
        assert_eq!(
            plain_evidence("a [bracket with no link"),
            "a [bracket with no link"
        );
        assert_eq!(plain_evidence("a [[unclosed"), "a [[unclosed");
    }

    #[test]
    fn markdown_structure_shows_the_words_only() {
        assert_eq!(
            plain_evidence("The **bus is ours** because [[Walking is great|walking]] matters."),
            "The bus is ours because walking matters."
        );
        assert_eq!(
            plain_evidence("- first point\n- second point"),
            "first point second point"
        );
        assert_eq!(
            plain_evidence("* item one\n2. item two"),
            "item one item two"
        );
        assert_eq!(
            plain_evidence("> [!NOTE]\n> Mind the wet platform."),
            "Mind the wet platform."
        );
        assert_eq!(
            plain_evidence("> [!NOTE] Mind the wet platform."),
            "Mind the wet platform."
        );
        assert_eq!(
            plain_evidence("## A heading\n\nBody words."),
            "A heading Body words."
        );
        assert_eq!(
            plain_evidence("Use `code` and *soft* words here."),
            "Use code and soft words here."
        );
        assert_eq!(plain_evidence("snake_case stays"), "snake_case stays");
        assert_eq!(plain_evidence("2 * 3 = 6"), "2 * 3 = 6");
        assert_eq!(
            plain_evidence("| Name | Buses |\n|---|---|\n| ours | yes |"),
            "Name Buses ours yes"
        );
    }
}

/// One line under a link entry: its plain text and the row a tap picks.
pub(crate) struct LinkLine {
    pub text: String,
    pub pick: ExpandedRow,
}

/// One Links entry: a single other note, whichever direction the links run.
/// The same note used to list twice — once as a graph hop row, once as a
/// Linked-here line — and count twice (owner, 15 Dec 2026). Lines from both
/// sources merge here, deduplicated by text.
pub(crate) struct LinkEntry {
    pub rel: String,
    pub title: String,
    pub incoming: bool,
    pub outgoing: bool,
    pub lines: Vec<LinkLine>,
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
    tension: bool,
    meta: String,
}

/// The entry at `rel`: an exact path match first, then case-insensitive. Two notes
/// whose paths differ only by case are distinct files on most stores; resolving
/// case-insensitively first would open the wrong one.
fn entry_by_rel<'a>(
    entries: &'a crate::entries::Entries,
    rel: &str,
) -> Option<&'a crate::store::Entry> {
    entries.iter().find(|e| e.meta.rel == rel).or_else(|| {
        entries
            .iter()
            .find(|e| e.meta.rel.eq_ignore_ascii_case(rel))
    })
}
impl Workspace {
    /// Opens a note by its library-relative path (exact match first, then case-insensitive).
    pub(crate) fn gx_open_note(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = entry_by_rel(&self.entries, rel).map(|e| e.id.clone());
        if let Some(id) = id {
            self.seed_title_from_graph_label(&id, window);
            self.open(&id, window, cx);
        }
    }

    /// Title travels: seed from this note's label on the canvas, as last painted
    /// (the anchor is its left middle; the box is its shaped width at 12 px).
    /// No painted label (decluttered away) means no seed: the open is unseeded.
    fn seed_title_from_graph_label(&mut self, id: &str, window: &Window) {
        let Some(title) = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| crate::settings::display_title(&e.title))
        else {
            return;
        };
        let origin = self.gx.origin.get();
        let anchor = self.gx.frame.borrow().as_ref().and_then(|f| {
            f.labels
                .iter()
                .find(|l| {
                    matches!(
                        l.style,
                        super::scene::LabelStyle::Note
                            | super::scene::LabelStyle::NoteBold
                            | super::scene::LabelStyle::NoteDim
                    ) && l.text == title
                })
                .map(|l| l.p)
        });
        let Some([x, y]) = anchor else { return };
        let label_size = px(12.);
        let mut style = window.text_style();
        style.font_family = crate::theme::ui_family().into();
        style.font_size = label_size.into();
        let run = style.to_run(title.len());
        let w = window
            .text_system()
            .shape_line(title.clone().into(), label_size, &[run], None)
            .width();
        self.title_seed = Some(crate::design::title_travel::TitleSeed {
            note: id.to_string(),
            label: Bounds::new(
                point(px(origin[0] + x), px(origin[1] + y) - px(8.5)),
                size(w, px(17.)),
            ),
            size: label_size,
            shown: title,
            at: crate::design::motion::now(),
        });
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
        let id = entry_by_rel(&self.entries, rel).map(|e| e.id.clone());
        let Some(id) = id else {
            return;
        };
        self.seed_title_from_graph_label(&id, window);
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
        let entry =
            |rel: &str| entry_by_rel(&self.entries, rel).map(|e| (e.id.clone(), e.title.clone()));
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
            entry_by_rel(entries, rel)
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
                let (quote, block, cut) = match (link_line, theirs) {
                    (Some((b, line)), _) => (line, Some(b), false),
                    (None, Some(q)) => (q.exact.clone(), Some(q.block as usize), q.cut),
                    (None, None) => (String::new(), None, false),
                };
                Some(PreviewData {
                    rel: other.clone(),
                    title: title_for(&self.entries, other),
                    needle: quote.clone(),
                    quote: shown_quote(&plain_evidence(&quote), cut),
                    block,
                    edge: Some(
                        hop.as_ref()
                            .map_or_else(|| edge.clone(), |h| h.edge.id.clone()),
                    ),
                    similar: ty == Some(EdgeType::SimilarTo),
                    live: None,
                    tension: ty == Some(EdgeType::PullsAgainst),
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
                    tension: false,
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
                    quote: shown_quote(&plain_evidence(&hit.quote), hit.cut),
                    block: Some(*block as usize),
                    edge: None,
                    similar: false,
                    live: Some(idx),
                    tension: false,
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
        let (show_rel, show_edge) = (d.rel.clone(), d.edge.clone());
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
                    .child("Preview in this note"),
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
                    .child("No passage saved for this connection.")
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
                    .child(
                        btn("gx-preview-show-graph", "Show in graph")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-preview-show-graph".into())
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx_show_in_graph(Some(show_rel.clone()), show_edge.clone(), cx)
                            })),
                    )
                    .when(d.tension, |x| {
                        let pick = row.clone();
                        x.child(
                            btn("gx-preview-compare", "Compare \u{2260}")
                                .h(px(28.))
                                .px(px(10.))
                                .text_size(px(12.5))
                                .debug_selector(|| "gx-preview-compare".into())
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if let Some(p) = w.gx.expanded.as_mut()
                                        && p.row == pick
                                    {
                                        p.compare = true;
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .when(dismiss.is_some(), |x| {
                        let edge = dismiss.clone().expect("similar preview has its edge");
                        x.child(
                            btn("gx-preview-no", "Not related")
                                .h(px(28.))
                                .px(px(10.))
                                .text_size(px(12.5))
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.gx.expanded = None;
                                    w.gx_dismiss(&edge, window, cx);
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
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.gx.expanded = None;
                                    w.gx_live_dismiss(idx, window, cx);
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

    /// The compare card under `row` when its preview asked for it, else `None`. Never
    /// on the Graph surface, whose own compare page stands instead.
    pub(crate) fn gx_compare_under(
        &mut self,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.view == crate::app::View::Graph {
            return None;
        }
        let ExpandedRow::Edge { edge, .. } = row else {
            return None;
        };
        if self
            .gx
            .expanded
            .as_ref()
            .is_some_and(|p| p.compare && &p.row == row)
        {
            Some(self.gx_compare_card(edge, cx))
        } else {
            None
        }
    }

    /// The tension compare card (slice B): both quoted sides, the reader's one-line
    /// reason between them, and the decisions — Open this note / Open the other note
    /// (highlighting each side's quote), Show in graph, Keep both (the frontmatter key
    /// only) and Not a contradiction. Two columns where the panel is wide, stacked past
    /// the wrap otherwise, with the ≠ divider either way. No contested span is marked:
    /// no stored span distinguishes the contested words, and inventing one would fake
    /// precision.
    pub(crate) fn gx_compare_card(
        &mut self,
        edge: &delu_graph::EdgeId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(me) = self.reader.path.clone() else {
            return div().into_any_element();
        };
        let Some(h) = self
            .gx_connections(&me, cx)
            .iter()
            .flat_map(|(_, hs)| hs.iter())
            .find(|h| &h.edge.id == edge)
            .cloned()
        else {
            return div().into_any_element();
        };
        let other_rel = h
            .other
            .note()
            .map(|k| k.as_str().to_owned())
            .unwrap_or_default();
        let (mine, theirs) = quotes_of(&h, &me);
        let mine_q = h.edge.quotes.iter().find(|q| q.note.as_str() == me);
        let theirs_q = h.edge.quotes.iter().find(|q| q.note.as_str() != me);
        let mine_block = mine_q.map_or(0, |q| q.block as usize);
        let theirs_block = theirs_q.map_or(0, |q| q.block as usize);
        let me_title =
            entry_by_rel(&self.entries, &me).map_or_else(|| me.clone(), |e| e.title.clone());
        let this_who = match self.note_date(&me) {
            d if d.is_empty() => format!("This note \u{b7} {me_title}"),
            d => format!("This note \u{b7} {d}"),
        };
        let other_who = match self.note_date(&other_rel) {
            d if d.is_empty() => format!("Theirs \u{b7} {}", title_of(&h)),
            d => format!("Theirs \u{b7} {d}"),
        };
        let reason = h.edge.reason.clone();
        let at = h.edge.at;
        let edge_open = edge.clone();
        let (edge_keep, edge_no) = (edge.clone(), edge.clone());
        let (me_open, other_open) = (me.clone(), other_rel.clone());
        let (me_keep, other_show) = (me.clone(), other_rel.clone());
        let (mine_needle, theirs_needle) = (mine.clone(), theirs.clone());
        div()
            .id("gx-compare-card")
            .debug_selector(|| "gx-compare-card".into())
            .flex()
            .flex_col()
            .gap(px(8.))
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
                    .child("Compare \u{2260} \u{b7} pulls against"),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .debug_selector(|| "gx-compare-side-this".into())
                            .flex_1()
                            .min_w(px(230.))
                            .child(quote(&this_who, &mine, 3)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .mt(px(18.))
                            .text_size(px(20.))
                            .text_color(c(Token::Ink3))
                            .child("\u{2260}"),
                    )
                    .child(
                        div()
                            .debug_selector(|| "gx-compare-side-other".into())
                            .flex_1()
                            .min_w(px(230.))
                            .child(quote(&other_who, &theirs, 3)),
                    ),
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
                            .debug_selector(|| "gx-compare-reason".into())
                            .child(r),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono())
                            .text_size(px(12.))
                            .text_color(c(Token::Ink3))
                            .child(format!("Delu \u{b7} noticed {}", ago(at))),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        btn("gx-compare-open-this", "Open this note")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-compare-open-this".into())
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_at_quote(&me_open, mine_block, &mine_needle, window, cx)
                            })),
                    )
                    .child(
                        btn("gx-compare-open-other", "Open the other note")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-compare-open-other".into())
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_at_quote(
                                    &other_open,
                                    theirs_block,
                                    &theirs_needle,
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        btn("gx-compare-show-graph", "Show in graph")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-compare-show-graph".into())
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.gx_show_in_graph(
                                    Some(other_show.clone()),
                                    Some(edge_open.clone()),
                                    cx,
                                )
                            })),
                    )
                    .child(
                        btn(
                            "gx-compare-keep-both",
                            "Keep both \u{b7} link as Pulls against",
                        )
                        .h(px(28.))
                        .px(px(10.))
                        .text_size(px(12.5))
                        .debug_selector(|| "gx-compare-keep-both".into())
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx.expanded = None;
                            w.gx_confirm_id(&edge_keep, Some(&me_keep), window, cx);
                        })),
                    )
                    .child(
                        btn("gx-compare-not-contradiction", "Not a contradiction")
                            .h(px(28.))
                            .px(px(10.))
                            .text_size(px(12.5))
                            .debug_selector(|| "gx-compare-not-contradiction".into())
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx.expanded = None;
                                w.gx_dismiss(&edge_no, window, cx);
                            })),
                    ),
            )
            .into_any_element()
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

    pub(crate) fn gx_dismiss(
        &mut self,
        edge: &delu_graph::EdgeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_soft_keyboard(window, cx);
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

    /// One wake-up, 8 seconds after the toast appears, and nothing in between. The
    /// task is stored and replaced by the next toast, so a second toast always
    /// gets its full 8 seconds (and only one timer is ever armed).
    fn gx_toast_timer(&mut self, cx: &mut Context<Self>) {
        self.gx.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(8))
                .await;
            let _ = this.update(cx, |w, cx| {
                w.gx.toast = None;
                w.gx.toast_task = None;
                cx.notify();
            });
        }));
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
                                        .child(kbd_s(
                                            crate::shortcuts::keys("\u{2318}Z"),
                                            c(Token::Ink3),
                                        ))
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

    /// The proposal card (spec 6.20, gallery `.cd.tn`): the one shape a proposed
    /// relation takes — its kind and "Suggested", the other note's name and its
    /// passage, Delu's reason as the ask, and Confirm / Not related / Open. The
    /// actions always show: a proposal is a decision waiting, not a row to pick.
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
        let (kind_label, other, their_q) = if mine_left {
            (
                capitalise(p.label),
                p.right_title.clone(),
                p.right_quote.clone(),
            )
        } else if mine_right {
            let l = match p.ty {
                EdgeType::Supports | EdgeType::ExpandsOn => {
                    format!("{} this note", capitalise(p.label))
                }
                _ => capitalise(p.label),
            };
            (l, p.left_title.clone(), p.left_quote.clone())
        } else {
            (
                capitalise(p.label),
                p.right_title.clone(),
                p.right_quote.clone(),
            )
        };
        let f = Filter::of(p.ty);
        let (e1, e2) = (p.clone(), p.edge.clone());
        let me1 = me.map(str::to_owned);
        let rel_open = if mine_left {
            p.right.as_str().to_owned()
        } else {
            p.left.as_str().to_owned()
        };
        let slug = format!("gx-proposal-card-{id}");
        div()
            .id(SharedString::from(id.to_owned()))
            .debug_selector(move || slug.clone())
            .flex()
            .flex_col()
            .p(px(8.))
            .pt(px(10.))
            .mb(px(8.))
            .mx(px(-8.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .when(focused, |d| d.border_2().border_color(c(Token::Focus)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight(600.))
                    .text_color(c(Token::Ink))
                    .child(sample(f, true, 28., c(Token::Raised)))
                    .child(div().min_w_0().child(kind_label))
                    .child(
                        div()
                            .debug_selector(|| "gx-proposal-meta".into())
                            .ml_auto()
                            .flex_none()
                            .font_weight(FontWeight(500.))
                            .text_size(px(11.))
                            .text_color(c(Token::Ink3))
                            .child("Suggested"),
                    ),
            )
            .child(
                div()
                    .mt(px(6.))
                    .text_size(px(14.))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink))
                    .child(other),
            )
            .when(!plain_evidence(&their_q).trim().is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .mt(px(2.))
                        .font_family(serif())
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .text_color(c(Token::Ink2))
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(plain_evidence(&their_q)),
                )
            })
            .when(!p.reason.trim().is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(c(Token::Ink))
                        .child(p.reason.clone()),
                )
            })
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        btn_primary(SharedString::from(format!("{id}-ok")), "Confirm")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_confirm(&e1, me1.as_deref(), window, cx)
                            })),
                    )
                    .child(
                        btn(SharedString::from(format!("{id}-no")), "Not related")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .on_click(
                                cx.listener(move |w, _, window, cx| w.gx_dismiss(&e2, window, cx)),
                            ),
                    )
                    .child(
                        btn(SharedString::from(format!("{id}-open")), "Open")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&rel_open, window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The source in short: the site and page, the scheme stripped, one line
    /// cut with an ellipsis when long; the full address on hover.
    fn gx_cite_source_line(source: &str) -> gpui::Stateful<gpui::Div> {
        let short = source
            .strip_prefix("https://")
            .or_else(|| source.strip_prefix("http://"))
            .unwrap_or(source)
            .to_owned();
        let sel_source = source.to_owned();
        div()
            .id(SharedString::from(format!("gx-cite-source-{sel_source}")))
            .debug_selector(move || format!("gx-cite-source-{sel_source}"))
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .font_family(mono())
            .text_size(px(11.5))
            .text_color(c(Token::Ink2))
            .tip(source, None)
            .child(short)
    }

    /// Open the other note at its citation of `source`: at the cites edge's
    /// anchored quote when it has one, else at the line naming the source.
    pub(crate) fn gx_cite_open(
        &mut self,
        other: &str,
        edge: &delu_graph::EdgeId,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(q) = self
            .gx_why(edge, cx)
            .iter()
            .find(|q| q.note.as_str() == other)
            .cloned()
        {
            self.gx_open_at_quote(other, q.block as usize, &q.exact, window, cx);
            return;
        }
        let Some(id) = entry_by_rel(&self.entries, other).map(|e| e.id.clone()) else {
            return;
        };
        self.seed_title_from_graph_label(&id, window);
        if !self.try_open(&id, window, cx) {
            return;
        }
        self.gx.expanded = None;
        let Some(ed) = self.editor.clone() else {
            return;
        };
        ed.update(cx, |e, cx| {
            let mut blocks = Vec::new();
            e.core.doc.for_each_block(|b| blocks.push(b.id));
            for (ord, bid) in blocks.iter().enumerate() {
                if e.select_exact_in_block(ord, source) {
                    e.scroll_to_block(*bid, cx);
                    break;
                }
            }
            cx.notify();
        });
    }

    /// One shared-citation card: proposal-card geometry and type — kind label
    /// with the Graph's citation sample, the other note's title in bold, the
    /// source in short, Open at the citation. Several notes on one source
    /// share the card (the source once), each its own clickable row.
    fn gx_cite_card(
        &self,
        cite: &crate::delu_graph::core::SharedCite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let source = cite.source.clone();
        let sel = format!("gx-cite-card-{source}");
        let title_of_rel = |rel: &str| {
            entry_by_rel(&self.entries, rel)
                .map(|e| e.title.clone())
                .unwrap_or_else(|| {
                    rel.rsplit('/')
                        .next()
                        .unwrap_or(rel)
                        .trim_end_matches(".md")
                        .to_owned()
                })
        };
        let mut card = div()
            .id(SharedString::from(format!("ci-{source}")))
            .debug_selector(move || sel.clone())
            .flex()
            .flex_col()
            .p(px(8.))
            .pt(px(10.))
            .mb(px(8.))
            .mx(px(-8.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight(600.))
                    .text_color(c(Token::Ink))
                    .child(sample(Filter::Cites, false, 28., c(Token::Raised)))
                    .child(div().min_w_0().child("Same source")),
            );
        if cite.others.len() == 1 {
            let o = &cite.others[0];
            let rel = o.other.as_str().to_owned();
            let title = title_of_rel(&rel);
            let el = gpui::ElementId::Name(SharedString::from(format!("ci-{source}-head")));
            let handle = crate::design::focus::handle(&el, window, cx);
            let focused = crate::design::focus::showing(&el, window, cx);
            let (rel_c, edge_c, src_c) = (rel.clone(), o.edge.clone(), source.clone());
            let (rel_k, edge_k, src_k) = (rel.clone(), o.edge.clone(), source.clone());
            let (rel_b, edge_b, src_b) = (rel.clone(), o.edge.clone(), source.clone());
            let open_sel = format!("gx-cite-open-{source}-{rel}");
            card = card
                .track_focus(&handle)
                .tab_index(0)
                .cursor_pointer()
                .when(focused, |d| d.border_2().border_color(c(Token::Focus)))
                .on_key_down(cx.listener(move |w, ev: &KeyDownEvent, window, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        // held, it acts once
                        crate::app::press_took(cx, window, crate::app::PressTook::Once);
                        w.gx_cite_open(&rel_k, &edge_k, &src_k, window, cx);
                    }
                }))
                .on_click(cx.listener(move |w, _, window, cx| {
                    w.gx_cite_open(&rel_c, &edge_c, &src_c, window, cx)
                }))
                .child(
                    div()
                        .mt(px(6.))
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(14.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .child(title),
                )
                .child(div().mt(px(2.)).child(Self::gx_cite_source_line(&source)))
                .child(
                    div().mt(px(10.)).flex().child(
                        btn(SharedString::from(open_sel.clone()), "Open")
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(px(12.))
                            .debug_selector(move || open_sel.clone())
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_cite_open(&rel_b, &edge_b, &src_b, window, cx)
                            })),
                    ),
                );
        } else {
            card = card.child(div().mt(px(6.)).child(Self::gx_cite_source_line(&source)));
            for o in &cite.others {
                let rel = o.other.as_str().to_owned();
                let title = title_of_rel(&rel);
                let el =
                    gpui::ElementId::Name(SharedString::from(format!("ci-{source}-{rel}-head")));
                let handle = crate::design::focus::handle(&el, window, cx);
                let focused = crate::design::focus::showing(&el, window, cx);
                let (rel_c, edge_c, src_c) = (rel.clone(), o.edge.clone(), source.clone());
                let (rel_k, edge_k, src_k) = (rel.clone(), o.edge.clone(), source.clone());
                let (rel_b, edge_b, src_b) = (rel.clone(), o.edge.clone(), source.clone());
                let open_sel = format!("gx-cite-open-{source}-{rel}");
                let note_sel = format!("gx-cite-note-{source}-{rel}");
                card = card.child(
                    div()
                        .id(el.clone())
                        .track_focus(&handle)
                        .tab_index(0)
                        .debug_selector(move || note_sel.clone())
                        .mt(px(4.))
                        .mx(px(-6.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(focused, |d| d.bg(c(Token::Paper3)))
                        .hover(|s| s.bg(c(Token::Paper3)))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .on_key_down(cx.listener(move |w, ev: &KeyDownEvent, window, cx| {
                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                // held, it acts once
                                crate::app::press_took(cx, window, crate::app::PressTook::Once);
                                w.gx_cite_open(&rel_k, &edge_k, &src_k, window, cx);
                            }
                        }))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx_cite_open(&rel_c, &edge_c, &src_c, window, cx)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(14.))
                                .font_weight(FontWeight(650.))
                                .text_color(c(Token::Ink))
                                .child(title),
                        )
                        .child(
                            btn(SharedString::from(open_sel.clone()), "Open")
                                .h(px(26.))
                                .px(px(8.))
                                .text_size(px(12.))
                                .flex_none()
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.gx_cite_open(&rel_b, &edge_b, &src_b, window, cx)
                                })),
                        ),
                );
            }
        }
        card.into_any_element()
    }

    /// A group heading directly above its own items (gallery `.gh`): the label in
    /// ink-3 semibold, its count at the right in mono. Callers push it only when
    /// the group has items — an empty group has no heading.
    fn gx_group_head(&self, slug: &str, text: &str, count: usize) -> Div {
        let slug = slug.to_owned();
        let mut head = div()
            .debug_selector(move || format!("gx-group-{slug}"))
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(14.))
            .pb(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight(600.))
            .text_color(c(Token::Ink3))
            .child(div().flex_1().min_w_0().child(text.to_owned()));
        if count > 0 {
            head = head.child(
                div()
                    .font_family(mono())
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(11.))
                    .child(count.to_string()),
            );
        }
        head
    }

    /// The groups of one note's connections, as the panel and the Graph's side panel show them:
    /// Tensions, then the one similar list (Near this paragraph, then Elsewhere in this note),
    /// then Related, then Links. A heading stands directly above its own items and only when
    /// the group has some.
    pub(crate) fn gx_groups(
        &mut self,
        me: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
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
        // The Graph inspector shows every group; the panel and sheet obey the chip.
        let filter = if self.view == crate::app::View::Graph {
            PanelFilter::All
        } else {
            self.gx.panel_filter
        };
        let show = |f: PanelFilter| filter == PanelFilter::All || filter == f;
        // Proposals belong to their relation's chip, proposed or confirmed alike: a proposed
        // pulls-against is a tension, the rest are related or links by type. Each renders as the
        // proposal card (Confirm / Not related) wherever it shows.
        let (pulls_prop, related_prop, links_prop): (
            Vec<&ProposalCard>,
            Vec<&ProposalCard>,
            Vec<&ProposalCard>,
        ) = props
            .iter()
            .fold((Vec::new(), Vec::new(), Vec::new()), |mut acc, p| {
                match panel_chip_of(p.ty) {
                    PanelFilter::Tensions => acc.0.push(p),
                    PanelFilter::Links => acc.2.push(p),
                    _ => acc.1.push(p),
                }
                acc
            });
        let tags = self.gx_shared_tags(me, cx);
        let mut prop_id = 0usize;
        let mut out: Vec<AnyElement> = Vec::new();
        let pulls = hops(&[EdgeType::PullsAgainst]);
        if show(PanelFilter::Tensions) && (!pulls.is_empty() || !pulls_prop.is_empty()) {
            out.push(
                self.gx_group_head("tensions", "Tensions", pulls.len() + pulls_prop.len())
                    .into_any_element(),
            );
            for p in &pulls_prop {
                let id = format!("pc-{prop_id}");
                prop_id += 1;
                out.push(self.gx_proposal_card(p, Some(me), false, &id, cx));
            }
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
                        .p(px(8.))
                        .pt(px(9.))
                        .pb(px(10.))
                        .mb(px(8.))
                        .mx(px(-8.))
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
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(title_of(h)),
                                )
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
                        .when(
                            !plain_evidence(&mine).trim().is_empty()
                                && !plain_evidence(&theirs).trim().is_empty(),
                            |d| d.child(div().h(px(6.))),
                        )
                        .child(quote("Theirs", &theirs, 2))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx_pick_or_open(pick.clone(), window, cx)
                        }))
                        .into_any_element(),
                );
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
                if let Some(compare) = self.gx_compare_under(&row_ref, cx) {
                    out.push(compare);
                }
            }
        }
        // The one similar list, under All and Related: passages near the paragraph being
        // written first (the live group, with its working states), then the similar
        // passages elsewhere in the library — no note twice across the two.
        if show(PanelFilter::Related) {
            if let Some(near) = self.gx_live_group(me, window, cx, false) {
                out.push(near);
            }
            let elsewhere = self.gx_elsewhere(me, cx);
            if !elsewhere.is_empty() {
                out.push(
                    self.gx_group_head("elsewhere", "Elsewhere in this note", elsewhere.len())
                        .into_any_element(),
                );
                for (i, h) in elsewhere.iter().enumerate() {
                    let rel = h
                        .other
                        .note()
                        .map(|k| k.as_str().to_owned())
                        .unwrap_or_default();
                    let row_ref = ExpandedRow::Edge {
                        edge: h.edge.id.clone(),
                        other: rel.clone(),
                    };
                    let evidence = self
                        .gx_why(&h.edge.id, cx)
                        .iter()
                        .find(|q| q.note.as_str() != me)
                        .map(|q| shown_quote(&q.exact, q.cut))
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| {
                            shown_quote(
                                &quotes_of(h, me).1,
                                h.edge
                                    .quotes
                                    .iter()
                                    .find(|q| q.note.as_str() != me)
                                    .is_some_and(|q| q.cut),
                            )
                        });
                    // Stable identity, not list position (review Medium): a result
                    // landing above must not move the focus ring to another card.
                    let stable = h.edge.id.as_str().to_owned();
                    out.push(self.gx_passage_card(
                        window,
                        &format!("gx-similar-row-{stable}"),
                        &format!("gx-similar-row-{i}"),
                        &format!("gx-similar-open-{stable}"),
                        None,
                        None,
                        &title_of(h),
                        &plain_evidence(&evidence),
                        &row_ref,
                        PassageOpen::Note(rel),
                        cx,
                    ));
                }
            }
        }
        let cites = self.gx_cites(me, cx);
        let qs = hops(&[EdgeType::SameQuestion]);
        let agree = hops(&[EdgeType::Supports, EdgeType::ExpandsOn]);
        if show(PanelFilter::Related)
            && (!qs.is_empty()
                || !agree.is_empty()
                || !related_prop.is_empty()
                || !tags.is_empty()
                || !cites.is_empty())
        {
            out.push(
                self.gx_group_head(
                    "related",
                    "Related",
                    qs.len() + agree.len() + related_prop.len() + tags.len() + cites.len(),
                )
                .into_any_element(),
            );
            for p in &related_prop {
                let id = format!("pc-{prop_id}");
                prop_id += 1;
                out.push(self.gx_proposal_card(p, Some(me), false, &id, cx));
            }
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
            for h in agree.iter() {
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
                let (_, theirs) = quotes_of(h, me);
                let row_ref = ExpandedRow::Edge {
                    edge: h.edge.id.clone(),
                    other: rel.clone(),
                };
                out.push(self.gx_row(
                    window,
                    &format!("ag-{}", h.edge.id.as_str()),
                    arrow,
                    &title_of(h),
                    &format!("{} \u{b7} {}", h.edge.ty.label(), day_month(h.edge.at)),
                    &theirs,
                    &row_ref,
                    cx,
                ));
                if let Some(preview) = self.gx_preview_under(&row_ref, cx) {
                    out.push(preview);
                }
            }
            // One "Same source" card per shared source (review, 15 Dec 2026):
            // counts as one item however many notes share it, and never hides
            // a near passage from the same note (see `gx_related_entry_notes`).
            for c in cites.iter() {
                out.push(self.gx_cite_card(c, window, cx));
            }
            if !tags.is_empty() {
                out.push(
                    div()
                        .flex()
                        .gap(px(6.))
                        .flex_wrap()
                        .pb(px(8.))
                        .font_family(mono())
                        .text_size(px(11.5))
                        .children(tags.iter().map(|(t, n)| {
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
        }
        // One entry per other note (see `gx_link_entries`): the arrow, the title,
        // the direction in plain words, and the linking lines under it.
        let entries = self.gx_link_entries(me, cx);
        if show(PanelFilter::Links) && (!entries.is_empty() || !links_prop.is_empty()) {
            out.push(
                self.gx_group_head("links", "Links", entries.len() + links_prop.len())
                    .into_any_element(),
            );
            for p in &links_prop {
                let id = format!("pc-{prop_id}");
                prop_id += 1;
                out.push(self.gx_proposal_card(p, Some(me), false, &id, cx));
            }
            if !entries.is_empty() {
                let mut rows: Vec<AnyElement> = Vec::new();
                for (ei, e) in entries.iter().enumerate() {
                    let (arrow, meta) = match (e.incoming, e.outgoing) {
                        (true, true) => ("\u{2190}\u{2192}", "You link to each other"),
                        (true, false) => ("\u{2190}", "Linked here"),
                        _ => ("\u{2192}", "You link to it here"),
                    };
                    let mut entry = div()
                        .debug_selector(move || format!("gx-link-entry-{ei}"))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .debug_selector(move || format!("gx-linked-title-{ei}"))
                                .min_h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .mx(px(-8.))
                                .px(px(8.))
                                .text_size(px(13.))
                                .child(
                                    div()
                                        .w(px(14.))
                                        .flex_none()
                                        .text_center()
                                        .font_family(mono())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(c(Token::Ink3))
                                        .child(arrow),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_weight(FontWeight(600.))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(e.title.clone()),
                                )
                                .child(
                                    div()
                                        .ml_auto()
                                        .flex_none()
                                        .font_family(mono())
                                        .font_weight(FontWeight::NORMAL)
                                        .text_size(px(11.))
                                        .text_color(c(Token::Ink3))
                                        .child(meta),
                                ),
                        );
                    for (li, line) in e.lines.iter().enumerate() {
                        let pick = line.pick.clone();
                        entry = entry.child(
                            div()
                                .id(SharedString::from(format!("ll-{ei}-{li}")))
                                .debug_selector(move || format!("gx-linked-line-{ei}-{li}"))
                                .mx(px(-8.))
                                .pl(px(30.))
                                .pr(px(8.))
                                .py(px(3.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(c(Token::Paper3)))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .text_color(c(Token::Ink2))
                                        .child(line.text.clone()),
                                )
                                .on_click(cx.listener(move |w, _, window, cx| {
                                    w.gx_pick_or_open(pick.clone(), window, cx)
                                }))
                                .into_any_element(),
                        );
                        if let Some(preview) = self.gx_preview_under(&line.pick, cx) {
                            entry = entry.child(preview);
                        }
                    }
                    rows.push(entry.into_any_element());
                }
                out.push(
                    div()
                        .debug_selector(|| "gx-linked-here".into())
                        .flex()
                        .flex_col()
                        .children(rows)
                        .into_any_element(),
                );
            }
        }
        // The working states (off, needs-download, indexing, failed...) go last,
        // after every group, under All only — never between groups or against a card.
        if filter == PanelFilter::All
            && let Some(state) = self.gx_live_group(me, window, cx, true)
        {
            out.push(state);
        }
        out
    }

    /// One similar-passage card (gallery `.cd`): the other note's name and its passage
    /// (plain text, three lines at most), nothing else. Its actions — Open, and for a
    /// near-this-paragraph hit Not related — show only on the picked card: picked by a
    /// tap or click on the card, or by Tab to the card and Enter/Space (the first touch
    /// tap picks, it never opens). The picked card stands raised with a border.
    #[allow(
        clippy::too_many_arguments,
        reason = "one card builder for the near and elsewhere lists"
    )]
    fn gx_passage_card(
        &self,
        window: &mut Window,
        slug: &str,
        sel: &str,
        open_sel: &str,
        no_sel: Option<&str>,
        dismiss_idx: Option<usize>,
        title: &str,
        passage: &str,
        row: &ExpandedRow,
        open: PassageOpen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picked = self.gx.expanded.as_ref().is_some_and(|p| &p.row == row);
        let pick = row.clone();
        let slug = slug.to_owned();
        let el = gpui::ElementId::Name(SharedString::from(format!("{slug}-head")));
        let handle = crate::design::focus::handle(&el, window, cx);
        let focused = crate::design::focus::showing(&el, window, cx);
        // Padding and border width never change with state (Hallmark: state is
        // surface, never geometry): the picked card gains a surface and its
        // actions, and its text stays exactly where it was (owner, 15 Dec 2026).
        let sel = sel.to_owned();
        let mut card = div()
            .id(SharedString::from(slug.clone()))
            .debug_selector(move || sel.clone())
            .flex()
            .flex_col()
            .p(px(8.))
            .mx(px(-8.))
            .mb(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(gpui::hsla(0., 0., 0., 0.))
            .when(picked, |d| {
                d.bg(c(Token::Raised)).border_color(c(Token::Rule2))
            })
            .when(!picked && focused, |d| d.bg(c(Token::Paper3)))
            .when(!picked, |d| d.hover(|s| s.bg(c(Token::Paper3))))
            .child(
                div()
                    .id(el.clone())
                    .track_focus(&handle)
                    .tab_index(0)
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.gx_pick_or_open(pick.clone(), window, cx)
                    }))
                    .on_key_down(cx.listener({
                        let row = row.clone();
                        move |w, ev: &KeyDownEvent, window, cx| {
                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                // held, it acts once
                                crate::app::press_took(cx, window, crate::app::PressTook::Once);
                                w.gx_pick_or_open(row.clone(), window, cx);
                            }
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight(600.))
                            .text_color(c(Token::Ink))
                            .child(title.to_owned()),
                    )
                    .when(!passage.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .mt(px(2.))
                                .font_family(serif())
                                .text_size(px(15.))
                                .line_height(px(21.))
                                .text_color(c(Token::Ink2))
                                .line_clamp(3)
                                .text_ellipsis()
                                .child(passage.to_owned()),
                        )
                    }),
            );
        if picked {
            let open_sel = open_sel.to_owned();
            let mut actions = div().flex().gap(px(6.)).mt(px(10.));
            actions = match open {
                PassageOpen::Note(rel) => actions.child(
                    btn(SharedString::from(open_sel.clone()), "Open")
                        .h(px(26.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .debug_selector(move || open_sel.clone())
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.gx_open_note(&rel, window, cx)),
                        ),
                ),
                PassageOpen::AtQuote { rel, block, quote } => actions.child(
                    btn(SharedString::from(open_sel.clone()), "Open")
                        .h(px(26.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .debug_selector(move || open_sel.clone())
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.gx_open_at_quote(&rel, block, &quote, window, cx)
                        })),
                ),
            };
            if let (Some(sel), Some(idx)) = (no_sel, dismiss_idx) {
                let sel = sel.to_owned();
                actions = actions.child(
                    btn(SharedString::from(sel.clone()), "Not related")
                        .h(px(26.))
                        .px(px(8.))
                        .text_size(px(12.))
                        .debug_selector(move || sel.clone())
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.gx_live_dismiss(idx, window, cx)),
                        ),
                );
            }
            card = card.child(actions);
        }
        card.into_any_element()
    }

    /// One row of the list: arrow, title and a meta line at the right (the verb, its
    /// date, or the link's direction), with the other note's quoted passage under it
    /// when the row has evidence. Its tap goes through [`Self::gx_pick_or_open`] with
    /// the row it names: a preview in the editor panel and sheet, a selection on the
    /// Graph. The expanded row stands shaded. The row is tabbable: Enter picks it.
    fn gx_row(
        &self,
        window: &mut Window,
        id: &str,
        arrow: &str,
        title: &str,
        meta: &str,
        evidence: &str,
        row: &ExpandedRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = row.clone();
        let sel = self.gx.expanded.as_ref().is_some_and(|p| p.row == row);
        let name = id.to_owned();
        let pick = row.clone();
        let evidence = plain_evidence(evidence);
        let bare = evidence.is_empty();
        let el = gpui::ElementId::Name(SharedString::from(format!("{id}-row")));
        let handle = crate::design::focus::handle(&el, window, cx);
        let focused = crate::design::focus::showing(&el, window, cx);
        div()
            .id(el.clone())
            .track_focus(&handle)
            .tab_index(0)
            .debug_selector(move || name.clone())
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .flex_col()
            .rounded(px(6.))
            .cursor_pointer()
            .when(sel || focused, |d| d.bg(c(Token::Paper3)))
            .hover(|s| s.bg(c(Token::Paper3)))
            .on_key_down(cx.listener({
                let pick = row.clone();
                move |w, ev: &KeyDownEvent, window, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        // held, it acts once
                        crate::app::press_took(cx, window, crate::app::PressTook::Once);
                        w.gx_pick_or_open(pick.clone(), window, cx);
                    }
                }
            }))
            .child(
                div()
                    .h(px(if bare { 36. } else { 24. }))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .whitespace_nowrap()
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
                    ),
            )
            .when(!bare, |d| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .pb(px(5.))
                        .font_family(serif())
                        .text_size(px(13.5))
                        .line_height(px(18.))
                        .text_color(c(Token::Ink2))
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(evidence.to_owned()),
                )
            })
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

    /// The panel's Linked here, both kinds of link: @mentions (`Workspace::linked_here`,
    /// lines included) and `[[wiki]]` links, which parsed docs carry as `delu-wiki:` marks
    /// rather than DocLinks — the listing named the linking notes
    /// (`SharedStore::wiki_backlinks`, the sidebar's scan, no file read), and each such note
    /// is parsed here once for its quoted lines. Cached per note in the Memo,
    /// keyed by the linking notes and their modified stamps (not the entries
    /// generation, which moves on every entries change and used to re-parse
    /// every linker in a render), so a draw never re-reads files.
    pub(crate) fn gx_linked_lines(&self) -> Rc<Vec<crate::editor::links::Backlink>> {
        let Some(id) = self.current.clone() else {
            return Rc::new(Vec::new());
        };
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
        let wiki_linkers: Vec<String> = self
            .store
            .wiki_backlinks(&stem)
            .into_iter()
            .filter(|l| l != &id)
            .collect();
        let mention_list = self.linked_here(&id);
        let key = {
            use std::hash::{Hash, Hasher};
            let stamps: std::collections::HashMap<&str, u64> = self
                .entries
                .iter()
                .map(|e| (e.id.as_str(), e.meta.modified))
                .collect();
            let mut wiki_sorted = wiki_linkers.clone();
            wiki_sorted.sort();
            let mut mention_ids: Vec<&str> = mention_list.iter().map(|b| b.id.as_str()).collect();
            mention_ids.sort_unstable();
            let mut h = std::hash::DefaultHasher::new();
            for l in &wiki_sorted {
                l.hash(&mut h);
                stamps.get(l.as_str()).hash(&mut h);
            }
            for m in &mention_ids {
                m.hash(&mut h);
                stamps.get(*m).hash(&mut h);
            }
            h.finish()
        };
        if let Some((at, k, list)) = &self.gx.memo.borrow().linked
            && at == &id
            && k == &key
        {
            return list.clone();
        }
        let mut wiki_lines: std::collections::HashMap<String, Vec<crate::model::DocLink>> =
            std::collections::HashMap::new();
        for linker in wiki_linkers {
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
        let mentions: std::collections::HashMap<String, Vec<crate::model::DocLink>> =
            mention_list.into_iter().map(|b| (b.id, b.lines)).collect();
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
        self.gx.memo.borrow_mut().linked = Some((id, key, out.clone()));
        out
    }

    /// The Links group as shown: one entry per other note (see [`LinkEntry`]),
    /// merging the graph hops (either direction) with the panel's Linked-here
    /// lines (incoming only, and not in the Graph view, as before). The group
    /// heading, the Links chip and the header count all read this one list, so
    /// a count is always the rows under it.
    pub(crate) fn gx_link_entries(&self, me: &str, cx: &gpui::App) -> Vec<LinkEntry> {
        let mut out: Vec<LinkEntry> = Vec::new();
        let slot = |out: &mut Vec<LinkEntry>, rel: &str, title: String| -> usize {
            if let Some(i) = out.iter().position(|e| e.rel == rel) {
                return i;
            }
            out.push(LinkEntry {
                rel: rel.to_owned(),
                title,
                incoming: false,
                outgoing: false,
                lines: Vec::new(),
            });
            out.len() - 1
        };
        let join = |line: &[(String, Option<String>)]| -> String {
            line.iter()
                .map(|(seg, _)| seg.as_str())
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let linked = if self.view == crate::app::View::Graph {
            Rc::new(Vec::new())
        } else {
            self.gx_linked_lines()
        };
        for (ty, hops) in self.gx_connections(me, cx).iter() {
            if !matches!(
                *ty,
                EdgeType::LinksTo | EdgeType::Embeds | EdgeType::RelatesTo
            ) {
                continue;
            }
            for h in hops {
                if h.edge.status == Status::Proposed {
                    continue;
                }
                let Some(key) = h.other.note() else {
                    continue;
                };
                let rel = key.as_str().to_owned();
                let i = slot(&mut out, &rel, title_of(h));
                let mine = from_me(h, me);
                if mine {
                    out[i].outgoing = true;
                } else {
                    out[i].incoming = true;
                }
                let other_id = entry_by_rel(&self.entries, &rel).map(|e| e.id.clone());
                let text = if mine {
                    other_id
                        .as_deref()
                        .and_then(|oid| {
                            self.entries
                                .iter()
                                .find(|e| e.meta.rel == me)
                                .and_then(|e| e.links.iter().find(|l| l.target == oid))
                                .map(|l| join(&l.line))
                                .filter(|t| !t.is_empty())
                        })
                        .unwrap_or_else(|| quotes_of(h, me).0)
                } else {
                    linked
                        .iter()
                        .find(|b| Some(b.id.as_str()) == other_id.as_deref())
                        .and_then(|b| b.lines.first())
                        .map(|l| join(&l.line))
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| quotes_of(h, me).1)
                };
                let text = text.trim().to_owned();
                if !text.is_empty() && !out[i].lines.iter().any(|l| l.text == text) {
                    out[i].lines.push(LinkLine {
                        text,
                        pick: ExpandedRow::Edge {
                            edge: h.edge.id.clone(),
                            other: rel.clone(),
                        },
                    });
                }
            }
        }
        for b in linked.iter() {
            let Some(entry) = self.entries.iter().find(|e| e.id == b.id) else {
                continue;
            };
            let rel = entry.meta.rel.clone();
            let i = slot(&mut out, &rel, entry.title.clone());
            out[i].incoming = true;
            for l in &b.lines {
                let text = join(&l.line);
                if text.is_empty() || out[i].lines.iter().any(|x| x.text == text) {
                    continue;
                }
                out[i].lines.push(LinkLine {
                    text,
                    pick: ExpandedRow::Linked {
                        from: b.id.clone(),
                        block: u32::try_from(l.block).unwrap_or(u32::MAX),
                    },
                });
            }
        }
        out
    }

    /// The filter chips under the panel header (gallery `.fl`): one row — All,
    /// Tensions, Related, Links — at every width from the panel minimum up. A chip
    /// shows its count only when it has one; the selected chip stands on the
    /// raised-muted fill.
    fn gx_filter_chips(
        &self,
        counts: PanelCounts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let filter = self.gx.panel_filter;
        let one = |value: PanelFilter,
                   name: &'static str,
                   window: &mut Window,
                   cx: &mut Context<Self>| {
            let on = filter == value;
            let count = counts.of(value);
            let el = gpui::ElementId::Name(SharedString::from(format!("cx-chip-{name}")));
            let handle = crate::design::focus::handle(&el, window, cx);
            let focused = crate::design::focus::showing(&el, window, cx);
            let mut chip = div()
                .id(el)
                .track_focus(&handle)
                .tab_index(0)
                .debug_selector(move || format!("cx-filter-{name}"))
                .h(px(28.))
                .px(px(7.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(3.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(if on {
                    FontWeight(650.)
                } else {
                    FontWeight(500.)
                })
                .text_color(if on { c(Token::Ink) } else { c(Token::Ink2) })
                .when(on || focused, |d| d.bg(c(Token::Paper3)))
                .hover(|s| s.bg(c(Token::Paper3)))
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx.panel_filter = value;
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |w, ev: &KeyDownEvent, window, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        // held, it acts once
                        crate::app::press_took(cx, window, crate::app::PressTook::Once);
                        w.gx.panel_filter = value;
                        cx.notify();
                    }
                }))
                .child(div().flex_none().child(value.label()));
            if count > 0 {
                chip = chip.child(
                    div()
                        .flex_none()
                        .font_family(mono())
                        .text_size(px(11.))
                        .text_color(c(Token::Ink3))
                        .child(count.to_string()),
                );
            }
            chip
        };
        div()
            .debug_selector(|| "gx-filter-chips".into())
            .flex()
            .gap(px(2.))
            .child(one(PanelFilter::All, "All", window, cx))
            .child(one(PanelFilter::Tensions, "Tensions", window, cx))
            .child(one(PanelFilter::Related, "Related", window, cx))
            .child(one(PanelFilter::Links, "Links", window, cx))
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

    /// The 340 px column beside the note: header (Show in graph, slice B), the filter
    /// chips, the one grouped list, and the footer. With a tension compare open on
    /// desktop the column widens to a 640 px overlay at the right edge, absolute over
    /// the editor, so the note's measure never shrinks for it.
    ///
    /// `pane_w` is the page pane (the window less the sidebar). Where the panel would leave less than
    /// the text measure's side of the pane it is the phone's sheet instead (owner, 5 Dec 2026), so the
    /// measure never shrinks for the panel.
    pub(crate) fn gx_panel(
        &mut self,
        pane_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.gx.note_connections {
            return None;
        }
        let me = self.reader.path.clone()?;
        self.gx_need_similar(cx);
        let counts = self.gx_panel_counts(&me, cx);
        let count = counts.all;
        // on a phone the column is a sheet over the foot of the note (design/ideas/phone-connections.png),
        // and so it is wherever a column would eat into the measure (B2-12): the panel shrinks
        // toward its minimum first, and only where even that leaves the note too little room
        // does it become the sheet.
        let sheet = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
            || pane_w - PANEL_MIN_W < PANEL_MIN_CONTENT;
        let panel_w = self.gx_panel_w(pane_w);
        let compare_open = !sheet && self.gx.expanded.as_ref().is_some_and(|p| p.compare);
        let groups = self.gx_groups(&me, window, cx);
        let body = if groups.is_empty() {
            // An empty filter says what is empty there, never that nothing exists anywhere.
            let (head, line) = match self.gx.panel_filter {
                PanelFilter::Tensions => (
                    "No tensions in this note",
                    "When another note disagrees with this one, it shows here.",
                ),
                PanelFilter::Related => (
                    "Nothing related yet",
                    "Passages near this paragraph, similar notes, same question, backs up, expands on and shared tags appear here.",
                ),
                PanelFilter::Links => ("No links here", "Type @ or [[ to link to a note."),
                _ => (
                    "No connections yet",
                    "Link to a note: type @ or [[, or keep writing.",
                ),
            };
            div()
                .debug_selector(|| "gx-panel-empty".into())
                .flex()
                .flex_col()
                .pt(px(20.))
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(c(Token::Ink2))
                .child(
                    div()
                        .debug_selector(|| "gx-panel-empty-head".into())
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .child(head),
                )
                .child(div().child(line))
                .into_any_element()
        } else {
            div().flex().flex_col().children(groups).into_any_element()
        };
        let me_show = me.clone();
        let show_el = if sheet {
            icon_btn("cx-show-in-graph", "dl-graph")
                .size(px(40.))
                .debug_selector(|| "cx-show-in-graph".into())
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx_show_in_graph(Some(me_show.clone()), None, cx)
                }))
                .into_any_element()
        } else {
            btn("cx-show-in-graph", "Show in graph")
                .h(px(28.))
                .px(px(10.))
                .text_size(px(12.5))
                .debug_selector(|| "cx-show-in-graph".into())
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.gx_show_in_graph(Some(me_show.clone()), None, cx)
                }))
                .into_any_element()
        };
        let chips = self.gx_filter_chips(counts, window, cx);
        let foot = self.gx_panel_foot(window, cx);
        let resize_handle = self.gx_panel_resize_handle(window, cx);
        let inner = div()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(c(Token::Paper))
            .when(compare_open, |d| {
                d.debug_selector(|| "gx-panel-wide".into())
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(640.))
                    .border_l_1()
                    .border_color(c(Token::Rule))
                    .shadow(crate::design::shadow::popover())
                    .occlude()
            })
            .when(!compare_open && !sheet, |d| {
                d.w(px(panel_w))
                    .h_full()
                    .border_l_1()
                    .border_color(c(Token::Rule))
            })
            .when(sheet, |d| d.h_full())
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
                            .pl(px(18.))
                            .pr(px(10.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight(650.))
                                    .child("Connections"),
                            )
                            .when(count > 0, |d| d.child(num(count.to_string())))
                            .child(
                                div()
                                    .ml_auto()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .child(show_el)
                                    .child(icon_btn("cx-close", "dl-x").size(px(40.)).on_click(
                                        cx.listener(|w, _, _, cx| {
                                            w.gx.note_connections = false;
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(div().px(px(12.)).pb(px(10.)).child(chips)),
            )
            .child(
                div()
                    .id("gx-panel-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.gx.scroll)
                    // Padding lives on the content, not the scroll container: padding
                    // on the scroller is not subtracted from the width text wraps at,
                    // so clamped quotes painted past the card at the minimum width
                    // (owner QA, 15 Dec 2026; the Graph side panel already pads inside).
                    .child(
                        div()
                            .w_full()
                            .pl(px(18.))
                            .pr(px(16.))
                            .pt(px(2.))
                            .child(body),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "gx-panel-foot".into())
                    .min_h(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(18.))
                    .py(px(5.))
                    .border_t_1()
                    .border_color(c(Token::Rule))
                    .font_family(mono())
                    .text_size(px(11.))
                    .text_color(c(Token::Ink3))
                    .children(foot),
            );
        // delu 0154: a predictive Back gesture in flight carries the sheet down by
        // its progress through its own height (62% of the window); Motion Off never
        // follows. Without a gesture the sheet keeps its bottom-anchored placement.
        let back_top = if sheet && crate::design::motion::animating() {
            window.back_progress().map(|p| {
                let vh = f32::from(window.viewport_size().height);
                vh * (1. - 0.62) + crate::delu_mobile::sheet::back_dy(p, vh * 0.62)
            })
        } else {
            None
        };
        Some(
            div()
                .id("gx-panel")
                .debug_selector(|| "gx-panel".into())
                .flex()
                .flex_col()
                .flex_none()
                .when(!sheet, |d| d.relative().w(px(panel_w)).h_full())
                .when(sheet, |d| {
                    d.debug_selector(|| "gx-panel-sheet".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .when(back_top.is_none(), |d| d.bottom_0())
                        .when_some(back_top, |d, top| d.top(px(top)))
                        .h(gpui::relative(0.62))
                        .rounded_t(px(16.))
                        .border_t_1()
                        .border_color(c(Token::Rule2))
                        .shadow(crate::design::shadow::popover())
                        .occlude()
                })
                .min_h_0()
                .child(inner)
                .when(!sheet, |d| d.child(resize_handle))
                .into_any_element(),
        )
    }
}

impl Workspace {
    /// Whether the Connections panel is drawn as the phone's sheet this frame: on a compact layout,
    /// or where even the minimum panel would take room from the text measure (B2-12).
    pub(crate) fn gx_panel_is_sheet(&self, window: &Window) -> bool {
        let layout = crate::delu_mobile::metrics::current();
        let vw = f32::from(window.viewport_size().width);
        let pane_w =
            crate::delu_mobile::pane_width(layout, vw, self.sidebar_open, self.sidebar_w(window));
        layout == crate::delu_mobile::Layout::Compact || pane_w - PANEL_MIN_W < PANEL_MIN_CONTENT
    }

    /// The panel column's width in a pane of `pane_w`: the dragged width clamped to
    /// [minimum, maximum], shrunk toward the minimum before the note's measure
    /// shrinks (the pane keeps at least [`PANEL_MIN_CONTENT`] beside it).
    pub(crate) fn gx_panel_w(&self, pane_w: f32) -> f32 {
        let want = self.connections_width.clamp(PANEL_MIN_W, PANEL_MAX_W);
        let by_pane = (pane_w - PANEL_MIN_CONTENT).max(PANEL_MIN_W);
        want.clamp(PANEL_MIN_W, PANEL_MAX_W.min(by_pane))
    }

    /// The Graph side panel's width: the same dragged width, clamped to the Graph's pane.
    pub(crate) fn gx_side_w(&self, window: &Window) -> f32 {
        let layout = crate::delu_mobile::metrics::current();
        let vw = f32::from(window.viewport_size().width);
        let pane =
            crate::delu_mobile::pane_width(layout, vw, self.sidebar_open, self.sidebar_w(window));
        self.gx_panel_w(pane)
    }

    /// Persist the dragged panel width (the sidebar's pattern); a save that fails says so once.
    fn gx_panel_save_width(&mut self, cx: &mut Context<Self>) {
        let mut s = self.store.settings();
        s.connections_width = Some(self.connections_width);
        if self.store.save_settings(&s).is_err() {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                crate::settings::tr("无法保存面板宽度", "Could not save the panel width"),
                cx,
            );
        }
    }

    /// The panel footer's truthful state, read off the graph engine this frame: checking now
    /// (a calm pulse, only while work runs and motion is on), waiting for what, up to date with
    /// the real landing time, off, paused with the reason, or failed with Try again. It says
    /// which part stays here (the index, similar passages) and which goes to the provider
    /// (relation checks). No fixed strings.
    /// The download line, when it is the footer's turn to say it: a check under way, a failure
    /// and a pause each come first there.
    fn gx_foot_download(&self, cx: &Context<Self>) -> Option<(String, bool)> {
        let st = self.graph.read(cx).status();
        let failed = st.error.is_some() && !self.reader.no_ai();
        let paused = self.reader.stopped.is_some()
            && self
                .reader
                .stopped_active(crate::delu_reader::clock::now_ms());
        if st.checking || failed || paused {
            return None;
        }
        self.download_line()
    }

    fn gx_panel_foot(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::delu_graph::model::Phase;
        let st = self.graph.read(cx).status();
        let prefs = crate::settings::prefs();
        let off_words = crate::delu_ai_rows::comparing_off_words(&prefs);
        let ai_on = off_words.is_none();
        // No AI is its own state: nothing is "off" there and nothing offers to turn it on.
        let no_ai = self.reader.held == crate::delu_reader::state::Hold::NoProvider
            || prefs.reader.provider == crate::delu_settings::Provider::NotConnected;
        let meaning_on = crate::delu_sync::prefs::get().meaning_search;
        let turn_on = !ai_on
            && !no_ai
            && st.error.is_none()
            && !st.checking
            && matches!(st.phase, Phase::Ready);
        let search_missing = meaning_on
            && crate::delu_sync::capability::meaning_search(self)
                == crate::delu_sync::capability::MeaningSearch::NeedsDownload;
        // Checking before an old error (review Medium): while a check runs, the
        // line says so; the failure shows again only if that check fails too.
        // Then the reader's own stopped/paused state in the bar's shared words
        // (`stopped_line`/`held_phrase`): the bar and the panel never say two
        // different things at once. Then this panel's own phases.
        let (text, working, failed, off_line) = if st.checking {
            ("Looking for tensions\u{2026}".to_owned(), true, None, false)
        } else if let Some(e) = st.error.as_ref().filter(|_| !self.reader.no_ai()) {
            // One plain line from the shared mapping (`delu_reader::plain_llm_failure`):
            // never the provider's raw body, which stays in the call log. A local
            // model that stopped answering (or took too long) says so by name, the
            // same shared line the toast and the bar use.
            (
                crate::delu_settings::local_panel_line(&crate::settings::prefs().reader, e),
                false,
                Some(e.action),
                false,
            )
        } else if let Some(s) = self.reader.stopped.as_ref().filter(|_| {
            self.reader
                .stopped_active(crate::delu_reader::clock::now_ms())
        }) {
            (
                crate::delu_reader::state::stopped_line(
                    s,
                    crate::delu_reader::env::tz_offset_at_ms(s.until_ms),
                ),
                false,
                None,
                false,
            )
        } else if let Some((line, moving)) = self.gx_foot_download(cx) {
            (line, moving, None, false)
        } else if let Some(phrase) = crate::delu_reader::state::held_phrase(self.reader.held) {
            let mut line = phrase.to_owned();
            if let Some(f) = line.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            (line, false, None, false)
        } else {
            match st.phase {
                Phase::Building { done, total } => (
                    if total > 0 {
                        format!("Indexing your notes on this device \u{b7} {done}/{total}")
                    } else {
                        "Indexing your notes on this device".to_owned()
                    },
                    true,
                    None,
                    false,
                ),
                Phase::Loading => (
                    "Reading your notes on this device".to_owned(),
                    true,
                    None,
                    false,
                ),
                Phase::Off => ("No library index yet".to_owned(), false, None, false),
                Phase::Ready if no_ai => (
                    crate::delu_reader::state::say::CONNECT_IN_SETTINGS.to_owned(),
                    false,
                    None,
                    false,
                ),
                Phase::Ready if !ai_on => {
                    (off_words.unwrap_or_default().to_owned(), false, None, true)
                }
                Phase::Ready if st.held == crate::delu_reader::state::say::PERMISSION => (
                    // Plain words where the person stands, with Review
                    // beside: no hold words, the sheet is one press away.
                    crate::delu_reader::state::say::PERMISSION.to_owned(),
                    false,
                    None,
                    false,
                ),
                Phase::Ready if st.held == "no provider ready" => (
                    crate::delu_reader::state::say::CONNECT_IN_SETTINGS.to_owned(),
                    false,
                    None,
                    false,
                ),
                Phase::Ready if !st.held.is_empty() => (
                    format!(
                        "{}{}",
                        crate::delu_reader::state::Hold::from_reason(st.held)
                            .and_then(crate::delu_reader::state::held_phrase)
                            .map(|p| {
                                let mut c = p.chars();
                                match c.next() {
                                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                    None => p.to_owned(),
                                }
                            })
                            .unwrap_or_else(|| format!("Paused \u{b7} {}", st.held)),
                        if meaning_on {
                            " \u{b7} similar notes on this device"
                        } else {
                            ""
                        }
                    ),
                    false,
                    None,
                    false,
                ),
                Phase::Ready if st.stale => ("Waiting to update".to_owned(), false, None, false),
                Phase::Ready if st.pending_recheck => (
                    "Checks this note after your next edit".to_owned(),
                    false,
                    None,
                    false,
                ),
                Phase::Ready => {
                    if search_missing {
                        // "Up to date" alone would lie while similar notes are
                        // missing: say both, briefly (owner, 15 Dec 2026).
                        (
                            "Up to date \u{b7} similar notes not downloaded".to_owned(),
                            false,
                            None,
                            false,
                        )
                    } else {
                        let when = if st.last_ms > 0 {
                            format!(" \u{b7} updated {}", ago(st.last_ms))
                        } else {
                            String::new()
                        };
                        (format!("Up to date{when}"), false, None, false)
                    }
                }
            }
        };
        let mut out: Vec<AnyElement> = Vec::new();
        if working || failed.is_some() {
            let alpha = if working && crate::design::motion::animating() {
                window.request_animation_frame();
                let p = (crate::delu_reader::clock::now_ms() % 1600) as f32 / 1600.;
                let tri = if p < 0.5 { p * 2. } else { 2. - p * 2. };
                0.35 + 0.65 * tri
            } else {
                1.
            };
            out.push(
                div()
                    .debug_selector(|| "gx-foot-dot".into())
                    .w(px(6.))
                    .h(px(6.))
                    .rounded_full()
                    .flex_none()
                    .bg(c(Token::Ink3).opacity(alpha))
                    .into_any_element(),
            );
        }
        out.push(
            div()
                .debug_selector(|| "gx-foot-text".into())
                .flex_1()
                .min_w_0()
                .when(failed.is_some(), |d| d.text_color(c(Token::Ink)))
                .child(text)
                .into_any_element(),
        );
        match failed {
            Some(delu_reader::FailureAction::ChangeModel) => {
                out.push(
                    btn("gx-foot-change-model", "Change model")
                        .h(px(22.))
                        .px(px(8.))
                        .text_size(px(11.))
                        .flex_none()
                        .debug_selector(|| "gx-foot-change-model".into())
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.open_settings(crate::settings::Page::Reader, cx);
                        }))
                        .into_any_element(),
                );
            }
            Some(delu_reader::FailureAction::TryAgain) => {
                out.push(
                    btn("gx-foot-retry", "Try again")
                        .h(px(22.))
                        .px(px(8.))
                        .text_size(px(11.))
                        .flex_none()
                        .debug_selector(|| "gx-foot-retry".into())
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.graph.update(cx, |g, cx| g.retry_checks(cx));
                        }))
                        .into_any_element(),
                );
            }
            Some(_) => {}
            None if st.held == crate::delu_reader::state::say::PERMISSION => {
                out.push(
                    btn("gx-foot-choose", "Review")
                        .h(px(22.))
                        .px(px(8.))
                        .text_size(px(11.))
                        .flex_none()
                        .debug_selector(|| "gx-foot-choose".into())
                        .on_click(cx.listener(|_, _, _, cx| {
                            crate::delu_consent::request_relations(cx);
                        }))
                        .into_any_element(),
                );
            }
            None if turn_on && off_line => {
                // Leads to the existing consent, never around it: while consent is
                // held the sheet opens; only when no consent is needed does the
                // preference itself turn on.
                out.push(
                    btn("gx-foot-turn-on", "Turn on")
                        .h(px(22.))
                        .px(px(8.))
                        .text_size(px(11.))
                        .flex_none()
                        .debug_selector(|| "gx-foot-turn-on".into())
                        .on_click(cx.listener(|w, _, _, cx| {
                            if crate::delu_consent::live_held(cx) {
                                crate::delu_consent::review(cx);
                            } else {
                                w.set_pref(
                                    |p| {
                                        p.reader.tensions_row = true;
                                        p.graph.set_ai_relations(true);
                                    },
                                    cx,
                                );
                            }
                        }))
                        .into_any_element(),
                );
            }
            None => {}
        }
        out
    }

    /// The panel's left-edge resize handle: the shared strip (sidebar.rs), 15px on
    /// mouse input and 48dp centred on the edge on touch. Drag to resize,
    /// double-click for the default width — the second click lands on the drag
    /// overlay, which hears it (see [`Self::gx_panel_resize_overlay`]) — and
    /// \u{2190}/\u{2192} (Shift for a bigger step, Home for the default) once tabbed to.
    fn gx_panel_resize_handle(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let touch = crate::delu_mobile::touch_targets();
        let (hit, left, line_at) = if touch {
            (48., -24., 23.)
        } else {
            (15., -9., 8.)
        };
        let el = gpui::ElementId::Name("gx-panel-resize".into());
        let focused = crate::design::focus::showing(&el, window, cx);
        let mut strip = crate::sidebar::resize_strip(
            cx,
            "gx-panel-resize",
            left,
            hit,
            line_at,
            self.connections_drag,
            focused,
            |ws, clicks, _, cx| {
                if clicks >= 2 {
                    ws.connections_width = PANEL_DEFAULT_W;
                    // The reset is saved like every other width change (review
                    // Medium): showing the default is not keeping it.
                    ws.gx_panel_save_width(cx);
                    cx.notify();
                    return;
                }
                ws.connections_drag = true;
                cx.notify();
            },
        );
        let h = crate::design::focus::handle(&el, window, cx);
        strip = strip
            .track_focus(&h)
            .tab_index(0)
            .tip(
                "Drag to resize \u{b7} double-click for the default width",
                None,
            )
            .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.modifiers.modified() {
                    return;
                }
                let step = if ev.keystroke.modifiers.shift {
                    32.
                } else {
                    16.
                };
                if matches!(ev.keystroke.key.as_str(), "left" | "right" | "home") {
                    crate::app::press_list_key(cx, window, &ev.keystroke.key);
                }
                let next = match ev.keystroke.key.as_str() {
                    "left" => ws.connections_width + step,
                    "right" => ws.connections_width - step,
                    "home" => PANEL_DEFAULT_W,
                    _ => return,
                };
                ws.connections_width = next.clamp(PANEL_MIN_W, PANEL_MAX_W);
                ws.gx_panel_save_width(cx);
                cx.notify();
            }));
        strip.into_any_element()
    }

    /// While the panel edge is dragged, the shared full-window layer: the width
    /// follows the mouse from the window's right edge, a double-click still
    /// resets to the default, and the release saves the width.
    pub(crate) fn gx_panel_resize_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.connections_drag {
            return None;
        }
        Some(crate::sidebar::resize_overlay(
            cx,
            "gx-panel-resize-overlay",
            |ws, clicks, cx| {
                if clicks >= 2 {
                    ws.connections_width = PANEL_DEFAULT_W;
                    ws.gx_panel_save_width(cx);
                    cx.notify();
                }
            },
            |ws, x, window, cx| {
                let vw = f32::from(window.viewport_size().width);
                ws.connections_width = (vw - x).clamp(PANEL_MIN_W, PANEL_MAX_W);
                cx.notify();
            },
            |ws, cx| {
                ws.connections_drag = false;
                ws.gx_panel_save_width(cx);
                cx.notify();
            },
        ))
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
                .child(plain_evidence(text)),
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
    /// The model is arriving; `Some(p)` is its whole percent when known.
    Downloading(Option<u8>),
    Verifying,
    Loading,
    Failed(String),
    /// Meaning search is on but the model was never downloaded (the preference defaults on;
    /// the download waits for a tap). Nothing is running: the group offers the download
    /// instead of claiming work (owner evidence, 15 Dec 2026: "Indexing…" for 30 minutes).
    NeedsDownload,
    /// No model is missing and no index is ready, but no build is running either (deferred
    /// on battery, waiting its turn): the group waits honestly instead of claiming work.
    Waiting,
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
    download_pct: Option<u8>,
    verifying: bool,
    similar_ready: bool,
    hits: usize,
    building: bool,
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
        EmbedPhase::Downloading if verifying => return LiveState::Verifying,
        EmbedPhase::Downloading => return LiveState::Downloading(download_pct),
        EmbedPhase::Verifying => return LiveState::Verifying,
        EmbedPhase::Loading => return LiveState::Loading,
        EmbedPhase::Failed(e) => return LiveState::Failed(e.clone()),
        _ => {}
    }
    if hits > 0 {
        return LiveState::Hits;
    }
    if cap == MeaningSearch::NeedsDownload {
        // On and wanted, but the model is not here and nothing is fetching it: say so and
        // offer the download. (This read as Indexing for half an hour on a phone where the
        // download was never tapped: a working state with no work behind it.)
        return LiveState::NeedsDownload;
    }
    if !similar_ready {
        // Indexing only while a build actually runs; a deferred build (battery, its turn)
        // is waiting, and the group must not claim work nobody is doing.
        return if building {
            LiveState::Indexing
        } else {
            LiveState::Waiting
        };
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
    // Passage bases carry the `p:` prefix; the raw form is still matched so a
    // dismissal logged before the prefix existed keeps filtering.
    let now = [
        crate::delu_graph::build::passage_basis(q, h),
        crate::delu_graph::build::passage_basis(h, q),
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
            // A dropped query (a gate held: unfocused, battery, index not built) never ran, so its
            // paragraph may arm again when the gates open: only a pending one blocks a duplicate.
            if for_.note_rel == note_rel && for_.hash == hash && !for_.done {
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
    /// pref asks, and a non-empty paragraph (no word minimum). Then query the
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
        if for_.text.trim().is_empty() {
            self.gx_live_drop();
            return;
        }
        let Ok(me) = NoteKey::new(&for_.note_rel) else {
            self.gx_live_drop();
            return;
        };
        if !self.graph.read(cx).similar_ready() {
            // No index to query yet. Drop the arm without marking the words
            // queried, so readiness re-arms them (gx_changed) instead of the
            // paragraph looking checked while nothing was compared.
            self.gx.live_wake = None;
            self.gx.live_for = None;
            return;
        }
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
        let mut hits: Vec<super::LiveHit> = Vec::new();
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
            // One card per note in the near list (its best hit): a second passage
            // from the same note is the elsewhere list's business, not a repeat here.
            if hits.iter().any(|x| x.key == h.key) {
                continue;
            }
            hits.push(super::LiveHit {
                key: h.key,
                block: h.block,
                bytes: h.bytes,
                score: h.score,
                quote: ev.anchor.exact,
                hit_text: hit_text.to_owned(),
                query_note: me.clone(),
                query_hash: delu_graph::content_hash(&for_.text),
                cut: ev.cut,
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
    pub(crate) fn gx_live_dismiss(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_soft_keyboard(window, cx);
        let Some(hit) = self.gx.live_hits.get(idx).cloned() else {
            return;
        };
        // Logged against the note and paragraph that produced the hit, captured
        // with it: `live_for` may since have been re-armed to other text, and
        // dismissing against that would log a pair the user never saw.
        let a = hit.query_note.clone();
        let basis_now = crate::delu_graph::build::passage_basis(
            hit.query_hash,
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
    /// The "Near this paragraph" hits (slice D), or — with `at_end` — the working
    /// states (off, consent, downloading, failed, indexing, needs-download) with no
    /// heading. The hits stand in their own place at the head of the similar list;
    /// the states go last in the panel, after every group, with the normal gap
    /// (owner, 15 Dec 2026: the needs-download block sat against the last card
    /// between groups). Ready with no hits is `None` either way.
    pub(crate) fn gx_live_group(
        &mut self,
        me: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        at_end: bool,
    ) -> Option<AnyElement> {
        use crate::delu_sync::capability::meaning_search;
        let hits: Vec<super::LiveHit> = self.gx_near_hits(me, cx);
        // Looked for but not read yet is loading, never "isn't downloaded".
        let phase = match self.sync.embed {
            crate::delu_sync::EmbedPhase::Off if self.similar_coming() => {
                crate::delu_sync::EmbedPhase::Loading
            }
            ref phase => phase.clone(),
        };
        let state = live_state(
            meaning_search(self),
            crate::delu_sync::prefs::get().meaning_search,
            self.gx.live_consent,
            &phase,
            crate::delu_sync::embed::percent_of(self.sync.embed_received, self.sync.embed_total),
            self.sync.embed_verifying,
            self.graph.read(cx).similar_ready(),
            hits.len(),
            matches!(
                self.graph.read(cx).status().phase,
                crate::delu_graph::model::Phase::Building { .. }
            ),
        );
        // Ready and nothing near: no group at all — the panel's empty state (or the
        // other groups) says it. A heading over nothing is the old bug. Hits render
        // in place (`at_end == false`); the working states render only at the end.
        let show_hits = !at_end && state == LiveState::Hits;
        // Progress is said once: while the footer counts the download, the block above it
        // says nothing.
        let in_the_foot = matches!(state, LiveState::Downloading(_) | LiveState::Verifying)
            && self.gx_foot_download(cx).is_some();
        let show_state =
            at_end && state != LiveState::Hits && state != LiveState::Empty && !in_the_foot;
        if !show_hits && !show_state {
            return None;
        }
        // The heading stands only over actual hits; the working states (off,
        // downloading, waiting, ...) are notes without a heading, directly in
        // the list where the hits would be.
        let mut out: Vec<AnyElement> = Vec::new();
        if state == LiveState::Hits {
            out.push(
                self.gx_group_head("near", "Near this paragraph", hits.len())
                    .into_any_element(),
            );
        }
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
        // The reader's stopped/paused state stands in the panel footer with
        // the bar's shared lines (see `gx_panel_foot`), never here twice.
        match state {
            LiveState::DesktopOnly => {
                out.push(note(
                    "gx-live-desktop-only",
                    "Similar notes work only in the desktop app and on Android.".to_owned(),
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
                        .child("Find similar notes is off. It lists the passages closest to this paragraph here, word for word, on this device without AI.")
                        .child(
                            div()
                                .font_family(mono())
                                .text_size(px(11.))
                                .text_color(c(Token::Ink3))
                                .child("0 MB while off \u{b7} under a millisecond per check at 5,000 notes \u{b7} silent at idle"),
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
                                .child("On this device only. One 30 MB download, and it stays here. Your paragraphs never leave the device."),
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
            LiveState::Downloading(pct) => {
                out.push(note(
                    "gx-live-downloading",
                    match pct {
                        Some(p) => {
                            format!("Downloading the files for similar notes\u{2026} {p}%")
                        }
                        None => "Downloading the files for similar notes\u{2026}".to_owned(),
                    },
                    Some("30 MB once \u{b7} stays here \u{b7} typing never waits"),
                ));
            }
            LiveState::Verifying => {
                out.push(note(
                    "gx-live-verifying",
                    "Checking the files on this device\u{2026}".to_owned(),
                    Some("30 MB once \u{b7} stays here \u{b7} typing never waits"),
                ));
            }
            LiveState::Loading => {
                out.push(note(
                    "gx-live-loading",
                    "Loading similar notes on this device\u{2026}".to_owned(),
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
                        .child(crate::delu_sync::embed::failed_copy(&e))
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
            LiveState::NeedsDownload => {
                out.push(
                    div()
                        .debug_selector(|| "gx-live-needs-download".into())
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pb(px(10.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(c(Token::Ink2))
                        .child("Similar notes aren't downloaded yet. After one 30 MB download they are found on this device without AI.")
                        .child(
                            div()
                                .font_family(mono())
                                .text_size(px(11.))
                                .text_color(c(Token::Ink3))
                                .child("30 MB once \u{b7} stays here \u{b7} your paragraphs never leave the device"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .mt(px(2.))
                                .child(
                                    btn_primary("gx-live-download", "Download (30 MB, once)")
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(12.))
                                        .debug_selector(|| "gx-live-download".into())
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.sync_set_meaning_search(true, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                );
            }
            LiveState::Waiting => {
                out.push(note(
                    "gx-live-waiting",
                    "Indexing is waiting to run on this device.".to_owned(),
                    Some("it starts when the graph updates \u{b7} typing never waits"),
                ));
            }
            LiveState::Indexing => {
                out.push(note(
                    "gx-live-indexing",
                    "Indexing your notes on this device\u{2026}".to_owned(),
                    Some("between keystrokes \u{b7} typing never waits"),
                ));
            }
            LiveState::Empty => {
                out.push(note(
                    "gx-live-empty",
                    "Nothing close yet. Write a paragraph, pause, and close passages from your notes appear here, word for word.".to_owned(),
                    Some("checked on a pause, never per keystroke"),
                ));
            }
            LiveState::Hits => {
                for (j, hit) in hits.iter().enumerate() {
                    let orig_idx = self
                        .gx
                        .live_hits
                        .iter()
                        .position(|h| h.key == hit.key)
                        .unwrap_or(0);
                    let rel = hit.key.as_str().to_owned();
                    let title = entry_by_rel(&self.entries, &rel)
                        .map(|e| e.title.clone())
                        .unwrap_or_else(|| hit.key.title_hint().to_owned());
                    let row_ref = ExpandedRow::Live {
                        note: rel.clone(),
                        block: hit.block,
                        basis: delu_graph::content_hash(&hit.hit_text),
                    };
                    // Stable identity, not list position (review Medium): the
                    // row a result lands above keeps its focus ring and actions.
                    let stable = format!("{}-{}", hit.key.as_str(), hit.block);
                    out.push(self.gx_passage_card(
                        window,
                        &format!("gx-live-hit-{stable}"),
                        &format!("gx-live-hit-{j}"),
                        &format!("gx-live-open-{stable}"),
                        Some(&format!("gx-live-no-{stable}")),
                        Some(orig_idx),
                        &title,
                        &plain_evidence(&shown_quote(&hit.quote, hit.cut)),
                        &row_ref,
                        PassageOpen::AtQuote {
                            rel,
                            block: hit.block as usize,
                            quote: hit.quote.clone(),
                        },
                        cx,
                    ));
                }
            }
        }
        Some(
            div()
                .debug_selector(|| "gx-live-group".into())
                .flex()
                .flex_col()
                .when(at_end, |d| d.pt(px(14.)))
                .children(out)
                .into_any_element(),
        )
    }
}
