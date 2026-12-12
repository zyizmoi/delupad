//! Pick changes in History (docs/plans/history-scrub.md slice 5): keeping
//! single changes from a version, as bytes copied whole from the two texts
//! (`delu_sync::pick`). The state and the save wiring live here and in
//! `history.rs`; the rendering follows the owner-approved mockup in
//! `design/mockup-history-pick.html`. Nothing here writes the user's text
//! by any path other than `delu_sync::compose` + `render` into
//! `replace_text`.
//!
//! Display assembly is the only approximate part: block boundaries inside
//! shared stretches are found by blank-line scanning (the compose path
//! never depends on it — it works off the hunks directly).

use gpui::prelude::FluentBuilder;
use std::collections::BTreeSet;
use std::ops::Range;

use delu_sync::{Grain, HunkId, Hunks};
use gpui::*;

use crate::app::Workspace;
use crate::design::{Button, ButtonSize};
use crate::theme::Theme;

/// One row of the pick list: a frontmatter hunk, a collapsed stretch of
/// unchanged paragraphs, or one changed block's spans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickRow {
    Fm(usize),
    Collapsed(usize),
    Block { block: usize, spans: Vec<PickSpan> },
}

/// One inline piece of a changed block: shared text (from the note now,
/// byte-identical in the version) or one hunk to take or leave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickSpan {
    Shared(Range<usize>),
    Hunk(usize),
}

/// A clash pick in flight: the live note text at open and the byte span of
/// the clash pair in it, so saving splices the composed span into the live
/// note instead of replacing the whole note with the snapshot compose.
/// `segs` carries the two clash versions and the local version's byte range
/// in the local snapshot (round-1 review H3): saving composes only those
/// segments, so a taken hunk outside the clash can never duplicate text
/// into the span.
#[derive(Clone)]
pub struct ClashPick {
    pub live_text: String,
    pub span: std::ops::Range<usize>,
    /// (other version, local version, local version's range in the local
    /// snapshot text) when both were located at open.
    pub segs: Option<(String, String, std::ops::Range<usize>)>,
}

/// Whether two byte ranges overlap (empty ranges count at their point).
pub(crate) fn ranges_overlap(a: &std::ops::Range<usize>, b: &std::ops::Range<usize>) -> bool {
    (a.start < b.end && b.start < a.end)
        || (a.is_empty() && a.start >= b.start && a.start <= b.end)
        || (b.is_empty() && b.start >= a.start && b.start <= a.end)
}

/// The History pick state: the two texts lined up (`Hunks`), the set the
/// writer has taken from the version, and the view's transient bits.
pub struct PickState {
    /// The version being picked from (side A).
    pub version_name: String,
    /// Its tick label ("8 Dec, 14:05 · Before the rewrite").
    pub version_label: String,
    /// The version's raw text, for re-lining-up after an on-disk change.
    pub a_raw: String,
    /// The note's text as it was when the picks were made (side B, and the
    /// `expect_current` the save checks).
    pub b_text: String,
    pub hunks: Hunks,
    pub take_a: BTreeSet<HunkId>,
    /// Showing the rendered result in the page instead of the list.
    pub preview: bool,
    /// An editor result preview was entered at least once (so closing the
    /// pick must put the version back in the page).
    pub previewed_result: bool,
    /// Esc/Cancel with picks made: the "Drop your picks?" row is showing.
    pub confirm_drop: bool,
    /// The sentence menu is open for (block, sentence).
    pub menu_sentence: Option<(usize, usize)>,
    /// (title, line) shown above the list: the on-disk change, or a save error.
    pub error: Option<(String, String)>,
    /// Last span click (block, sentence, when) for double-click sentences.
    pub last_click: Option<(usize, usize, web_time::Instant)>,
    pub list_scroll: ScrollHandle,
    /// The pick view's title ("Pick what to keep", or "Review this merge").
    pub title: String,
    /// Set when this pick resolves a clash pair in the live note.
    pub clash: Option<ClashPick>,
}

impl PickState {
    pub fn new(version_name: String, version_label: String, a_raw: String, b_text: String) -> Self {
        let hunks = delu_sync::hunks(&a_raw, &b_text);
        PickState {
            version_name,
            version_label,
            a_raw,
            b_text,
            hunks,
            take_a: BTreeSet::new(),
            preview: false,
            previewed_result: false,
            confirm_drop: false,
            menu_sentence: None,
            error: None,
            last_click: None,
            list_scroll: ScrollHandle::new(),
            title: crate::settings::tr("要保留什么", "Pick what to keep").to_string(),
            clash: None,
        }
    }

    /// Flip one change.
    /// Whether a hunk may be taken in a clash pick: only hunks inside the
    /// clash segment (round-1 review H3).
    fn clash_allows(&self, h: &delu_sync::Hunk) -> bool {
        match &self.clash {
            Some(c) if c.segs.is_some() => {
                ranges_overlap(&h.b, &c.segs.as_ref().expect("checked").2)
            }
            _ => true,
        }
    }

    /// Flip one change.
    pub fn toggle_hunk(&mut self, id: HunkId) {
        if let Some(h) = self.hunks.as_slice().iter().find(|h| h.id == id)
            && !self.clash_allows(h)
        {
            return;
        }
        if !self.take_a.remove(&id) {
            self.take_a.insert(id);
        }
    }

    /// Flip every change of one sentence (all taken → none, else all).
    pub fn toggle_sentence(&mut self, block: usize, sentence: usize) {
        let ids: Vec<HunkId> = self
            .hunks
            .as_slice()
            .iter()
            .filter(|h| h.block == block && h.sentence == sentence && self.clash_allows(h))
            .map(|h| h.id)
            .collect();
        if !ids.is_empty() && ids.iter().all(|id| self.take_a.contains(id)) {
            for id in ids {
                self.take_a.remove(&id);
            }
        } else {
            for id in ids {
                self.take_a.insert(id);
            }
        }
    }

    /// Flip every change of one paragraph (all taken → none, else all).
    pub fn toggle_block(&mut self, block: usize) {
        let ids: Vec<HunkId> = self
            .hunks
            .as_slice()
            .iter()
            .filter(|h| h.block == block && self.clash_allows(h))
            .map(|h| h.id)
            .collect();
        if !ids.is_empty() && ids.iter().all(|id| self.take_a.contains(id)) {
            for id in ids {
                self.take_a.remove(&id);
            }
        } else {
            for id in ids {
                self.take_a.insert(id);
            }
        }
    }

    /// How many of the paragraph's changes are taken: 0, some, or all.
    pub fn block_taken(&self, block: usize) -> (usize, usize) {
        let mut taken = 0;
        let mut total = 0;
        for h in self.hunks.as_slice() {
            if h.block == block {
                total += 1;
                if self.take_a.contains(&h.id) {
                    taken += 1;
                }
            }
        }
        (taken, total)
    }

    /// The composed result text (only byte ranges of the two texts).
    pub fn result_text(&self) -> Result<String, delu_sync::Error> {
        let pieces = delu_sync::compose(&self.hunks, &self.take_a);
        delu_sync::render(self.hunks.a_text(), &self.b_text, &pieces)
    }
}

/// The composed region where `result` differs from `base`, expanded to
/// paragraph boundaries: common char prefix/suffix trimmed from both, then
/// widened to the surrounding blocks of `result` (a word-level diff inside a
/// paragraph still splices the whole paragraph, blanks around it excluded).
pub(crate) fn splice_region<'x>(result: &'x str, base: &str) -> &'x str {
    let (mut lo_r, mut lo_b) = (0, 0);
    let mut rit = result.char_indices();
    let mut bit = base.char_indices();
    loop {
        match (rit.next(), bit.next()) {
            (Some((ri, rc)), Some((bi, bc))) if rc == bc => {
                lo_r = ri + rc.len_utf8();
                lo_b = bi + bc.len_utf8();
            }
            _ => break,
        }
    }
    let mut hi_r = result.len();
    let mut rit = result.char_indices().rev();
    let mut bit = base.char_indices().rev();
    loop {
        match (rit.next(), bit.next()) {
            (Some((ri, rc)), Some((bi, bc))) if rc == bc && ri >= lo_r && bi >= lo_b => {
                hi_r = ri;
            }
            _ => break,
        }
    }
    let start = block_start(result, 0, lo_r);
    let end = result
        .get(hi_r..)
        .and_then(|s| s.find("\n\n"))
        .map_or(result.len(), |p| hi_r + p);
    result.get(start..end).unwrap_or_default()
}

/// Where a shared stretch's block starts: just past the last blank-line
/// boundary at or before `until` (display grouping only).
fn block_start(text: &str, from: usize, until: usize) -> usize {
    let slice = text.get(from..until).unwrap_or_default();
    match slice.rfind("\n\n") {
        Some(pos) => {
            let mut at = from + pos + 2;
            while text.get(at..at + 1) == Some("\n") {
                at += 1;
            }
            at.min(until)
        }
        None => from,
    }
}

/// Where a shared stretch's block ends: the first blank-line (or heading,
/// or fence) boundary at or after `from`, capped at `limit`.
fn block_end(text: &str, from: usize, limit: usize) -> usize {
    let slice = text.get(from..limit).unwrap_or_default();
    let mut end = limit;
    if let Some(pos) = slice.find("\n\n") {
        end = end.min(from + pos);
    }
    let mut at = from;
    while at < limit {
        let Some(nl) = text.get(at..limit).and_then(|s| s.find('\n')) else {
            break;
        };
        let line_start = at + nl + 1;
        if line_start >= limit {
            break;
        }
        let line = text.get(line_start..limit).unwrap_or_default();
        let first = line.lines().next().unwrap_or_default();
        if first.starts_with('#') || first.starts_with("```") {
            end = end.min(line_start.saturating_sub(1));
            break;
        }
        at = line_start;
    }
    end
}

/// Count of blank-line-separated chunks in `text` (fence-aware), for the
/// trailing collapsed run.
fn chunk_count(text: &str) -> usize {
    let mut chunks = 0usize;
    let mut in_chunk = false;
    let mut in_fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
        }
        if line.trim().is_empty() && !in_fence {
            in_chunk = false;
        } else if !in_chunk {
            in_chunk = true;
            chunks += 1;
        }
    }
    chunks
}

/// Assemble the display rows from the hunks: frontmatter hunks first (one
/// row each), then changed blocks in reading order with collapsed counts
/// between them from the block indices.
pub(crate) fn assemble(b: &str, hunks: &Hunks) -> Vec<PickRow> {
    let list = hunks.as_slice();
    let mut rows: Vec<PickRow> = Vec::new();
    let mut body: Vec<&delu_sync::Hunk> = Vec::new();
    for (i, h) in list.iter().enumerate() {
        if matches!(h.grain, Grain::FrontmatterKey | Grain::Frontmatter) {
            rows.push(PickRow::Fm(i));
        } else {
            body.push(h);
        }
    }
    let mut prev_block: Option<usize> = None;
    let mut cursor = 0usize; // B byte past the last consumed shared stretch
    let mut i = 0usize;
    while i < body.len() {
        let block = body[i].block;
        let mut group: Vec<&delu_sync::Hunk> = Vec::new();
        while i < body.len() && body[i].block == block {
            group.push(body[i]);
            i += 1;
        }
        let collapsed = match prev_block {
            Some(prev) => block.saturating_sub(prev + 1),
            None => block,
        };
        if collapsed > 0 {
            rows.push(PickRow::Collapsed(collapsed));
        }
        let limit = body.get(i).map_or(b.len(), |h| h.b.start);
        let start = block_start(b, cursor.min(group[0].b.start), group[0].b.start);
        let mut spans: Vec<PickSpan> = Vec::new();
        if start < group[0].b.start {
            spans.push(PickSpan::Shared(start..group[0].b.start));
        }
        for (k, h) in group.iter().enumerate() {
            let idx = list.iter().position(|x| x.id == h.id).unwrap_or(usize::MAX);
            if k > 0 && group[k - 1].b.end < h.b.start {
                spans.push(PickSpan::Shared(group[k - 1].b.end..h.b.start));
            }
            spans.push(PickSpan::Hunk(idx));
        }
        let last_end = group.last().map_or(start, |h| h.b.end);
        let end = block_end(b, last_end, limit.max(last_end));
        if last_end < end {
            spans.push(PickSpan::Shared(last_end..end));
        }
        rows.push(PickRow::Block { block, spans });
        prev_block = Some(block);
        cursor = end;
    }
    if let Some(last) = prev_block {
        let _ = last;
        let rest = b.get(cursor..).unwrap_or_default();
        let chunks = chunk_count(rest);
        if chunks > 0 {
            rows.push(PickRow::Collapsed(chunks));
        }
    }
    rows
}

/// Phone pick-bar button kinds (mockup `.btn.line` / `.btn.pri` / `.btn.ghost`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PhoneBtn {
    Line,
    Pri,
    Ghost,
}

impl Workspace {
    pub(crate) fn pick_list_active(&self) -> bool {
        self.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .is_some_and(|p| !p.preview)
    }

    /// The pick list (provisional rendering; see the module doc).
    pub(crate) fn render_pick(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.history.as_ref().and_then(|h| h.pick.as_ref()) else {
            return div().into_any_element();
        };
        let a_text = p.hunks.a_text().to_string();
        let b_text = p.b_text.clone();
        let rows = assemble(&b_text, &p.hunks);
        let taken = p.take_a.len();
        let total = p.hunks.len();
        let ink = Theme::text();
        let ink3 = Theme::text_caption();
        let well = crate::delu_theme::color(crate::delu_theme::Token::Well);
        let compact =
            f32::from(window.viewport_size().width) < crate::delu_mobile::size_class::PHONE_MAX;
        let raised = crate::delu_theme::color(crate::delu_theme::Token::Raised);
        let rule = Theme::line_divider();

        let mut list = div()
            .id("pick-list")
            .debug_selector(|| "pick-list".to_owned())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&p.list_scroll)
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(if compact { 16. } else { 24. }))
            .pt(px(if compact { 10. } else { 14. }))
            .pb(px(if compact { 10. } else { 20. }));
        for row in &rows {
            match row {
                PickRow::Fm(idx) => {
                    let hunk = &p.hunks.as_slice()[*idx];
                    let is_taken = p.take_a.contains(&hunk.id);
                    let key = fm_key(&a_text, &b_text, hunk);
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rule)
                            .bg(raised)
                            .child(
                                div()
                                    .w(px(74.))
                                    .flex_none()
                                    .font_family("Geist Mono")
                                    .text_size(px(12.))
                                    .text_color(ink3)
                                    .child(key),
                            )
                            .child(self.pick_hunk_spans(p, &a_text, &b_text, hunk, true))
                            .child(
                                Button::outline(("pick-fm", *idx))
                                    .sized(ButtonSize::Sm)
                                    .label(if is_taken { "Taken" } else { "As now" })
                                    .on_click({
                                        let hid = hunk.id;
                                        cx.listener(move |w, _, _, cx| w.toggle_pick_hunk(hid, cx))
                                    }),
                            ),
                    );
                }
                PickRow::Collapsed(n) => {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .mx(px(10.))
                            .my(px(6.))
                            .child(div().flex_1().h(px(1.)).bg(rule))
                            .child(div().flex_none().text_size(px(12.)).text_color(ink3).child(
                                if *n == 1 {
                                    "1 paragraph the same".to_string()
                                } else {
                                    format!("{n} paragraphs the same")
                                },
                            ))
                            .child(div().flex_1().h(px(1.)).bg(rule)),
                    );
                }
                PickRow::Block { block, spans } => {
                    let (bt, btot) = p.block_taken(*block);
                    let block_id = *block;
                    let all_taken = bt > 0 && bt >= btot;
                    let some_taken = bt > 0 && !all_taken;
                    let rule3 = crate::delu_theme::color(crate::delu_theme::Token::Rule3);
                    let circle = div()
                        .w(px(if compact { 26. } else { 20. }))
                        .h(px(if compact { 26. } else { 20. }))
                        .rounded_full()
                        .border_1()
                        .border_color(if all_taken {
                            crate::delu_theme::color(crate::delu_theme::Token::Ink)
                        } else {
                            rule3
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .when(some_taken, |d| d.bg(rule3))
                        .when(all_taken, |d| {
                            d.bg(crate::delu_theme::color(crate::delu_theme::Token::Ink))
                                .text_color(raised)
                        })
                        .child(if all_taken { "✓" } else { "" }.to_string());
                    let toggle = if compact {
                        div()
                            .id(("pick-block", block_id))
                            .debug_selector(move || format!("pick-block-{block_id}"))
                            .absolute()
                            .left(px(2.))
                            .top(px(2.))
                            .w(px(44.))
                            .h(px(44.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(circle)
                            .on_click(
                                cx.listener(move |w, _, _, cx| w.toggle_pick_block(block_id, cx)),
                            )
                    } else {
                        circle
                            .id(("pick-block", block_id))
                            .debug_selector(move || format!("pick-block-{block_id}"))
                            .absolute()
                            .left(px(12.))
                            .top(px(13.))
                            .on_click(
                                cx.listener(move |w, _, _, cx| w.toggle_pick_block(block_id, cx)),
                            )
                    };
                    let mut para = div()
                        .relative()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rule)
                        .bg(raised)
                        .pl(px(if compact { 48. } else { 44. }))
                        .pr(px(12.))
                        .pt(px(10.))
                        .pb(px(10.))
                        .child(toggle)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(2.))
                                .min_w_0()
                                .children(spans.iter().map(|sp| {
                                    self.pick_span(p, &a_text, &b_text, sp, ink, ink3, cx)
                                })),
                        );
                    if let Some((mb, ms)) = p.menu_sentence
                        && mb == *block
                    {
                        let sentence = ms;
                        let sentence_taken = {
                            let ids: Vec<HunkId> = p
                                .hunks
                                .as_slice()
                                .iter()
                                .filter(|hh| hh.block == mb && hh.sentence == ms)
                                .map(|hh| hh.id)
                                .collect();
                            !ids.is_empty() && ids.iter().all(|id| p.take_a.contains(id))
                        };
                        if compact {
                            para = para.child(
                                div().mt(px(6.)).flex().gap(px(6.)).child(
                                    Button::outline("pick-sentence")
                                        .sized(ButtonSize::Sm)
                                        .debug_name("pick-sentence")
                                        .label(if sentence_taken {
                                            "Leave this sentence"
                                        } else {
                                            "Take this sentence"
                                        })
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            w.toggle_pick_sentence(block_id, sentence, cx)
                                        })),
                                ),
                            );
                        } else {
                            let menu_row =
                                |label: &'static str,
                                 highlighted: bool,
                                 name: &'static str,
                                 cx: &mut Context<Self>| {
                                    div()
                                        .id(name)
                                        .debug_selector(move || name.to_owned())
                                        .px(px(10.))
                                        .py(px(5.))
                                        .rounded(px(5.))
                                        .when(highlighted, |d| {
                                            d.bg(crate::delu_theme::color(
                                                crate::delu_theme::Token::Paper3,
                                            ))
                                        })
                                        .child(label)
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            w.toggle_pick_sentence(block_id, sentence, cx)
                                        }))
                                };
                            para = para.child(
                                div()
                                    .absolute()
                                    .left(px(190.))
                                    .top(px(38.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .p(px(5.))
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(crate::delu_theme::color(
                                        crate::delu_theme::Token::Rule2,
                                    ))
                                    .bg(raised)
                                    .shadow_lg()
                                    .child(menu_row(
                                        if sentence_taken {
                                            "Leave this sentence"
                                        } else {
                                            "Take this sentence"
                                        },
                                        true,
                                        "pick-sentence",
                                        cx,
                                    ))
                                    .child(menu_row(
                                        if sentence_taken {
                                            "Take this sentence"
                                        } else {
                                            "Leave this sentence"
                                        },
                                        false,
                                        "pick-sentence-alt",
                                        cx,
                                    )),
                            );
                        }
                    }
                    list = list.child(para);
                }
            }
        }

        let count_text = if taken == 0 {
            crate::settings::tr("还没选任何改动", "Nothing taken yet").to_string()
        } else if taken == 1 {
            format!("1 of {total} changes taken")
        } else {
            format!("{taken} of {total} changes taken")
        };
        let _ = ink;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .h_full()
            .bg(well)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(if compact { 16. } else { 24. }))
                    .pt(px(if compact { 12. } else { 16. }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(p.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .border_1()
                                    .border_color(Theme::line_divider())
                                    .rounded(px(999.))
                                    .px(px(10.))
                                    .child(p.version_label.clone()),
                            ),
                    )
                    .child(div().text_size(px(12.)).text_color(ink3).child(if compact {
                        crate::settings::tr("轻点一处改动即可采用。", "Tap a change to take it.")
                    } else {
                        crate::settings::tr(
                            "加下划线的是此版本的内容。点击一处改动即可采用。",
                            "Underlined text is from this version. Click a change to take it.",
                        )
                    }))
                    .when_some(p.error.clone(), |d, (title, line)| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .border_1()
                                .border_color(Theme::line_divider())
                                .rounded(px(8.))
                                .p(px(10.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Theme::danger())
                                        .child(title),
                                )
                                .child(div().text_size(px(12.)).text_color(ink3).child(line)),
                        )
                    })
                    .when(p.confirm_drop, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(crate::settings::tr(
                                            "放弃所选改动？",
                                            "Drop your picks?",
                                        )),
                                )
                                .child(
                                    Button::destructive("pick-drop")
                                        .sized(ButtonSize::Sm)
                                        .label(crate::settings::tr("放弃", "Drop"))
                                        .on_click(
                                            cx.listener(|w, _, window, cx| {
                                                w.close_pick(window, cx)
                                            }),
                                        ),
                                )
                                .child(
                                    Button::outline("pick-keep")
                                        .sized(ButtonSize::Sm)
                                        .label(crate::settings::tr("继续选择", "Keep picking"))
                                        .on_click(cx.listener(|w, _, _, cx| w.keep_picking(cx))),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.))
                    .px(px(if compact { 16. } else { 24. }))
                    .py(px(if compact { 10. } else { 12. }))
                    .border_b_1()
                    .border_color(rule)
                    .when(!compact, |d| {
                        d.child(
                            Button::outline("pick-all-a")
                                .label(crate::settings::tr(
                                    "全部采用此版本",
                                    "All from this version",
                                ))
                                .on_click(cx.listener(|w, _, _, cx| w.pick_take_all(cx))),
                        )
                        .child(
                            Button::outline("pick-all-b")
                                .label(crate::settings::tr("全部保持现状", "All as it is now"))
                                .on_click(cx.listener(|w, _, _, cx| w.pick_clear_all(cx))),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(ink3)
                                .child(count_text.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::ghost("pick-cancel")
                                .label(crate::settings::tr("取消", "Cancel"))
                                .on_click(
                                    cx.listener(|w, _, window, cx| w.pick_escape(window, cx)),
                                ),
                        )
                        .child(
                            Button::outline("pick-preview")
                                .label(crate::settings::tr("预览", "Preview"))
                                .on_click(
                                    cx.listener(|w, _, window, cx| w.preview_pick(window, cx)),
                                ),
                        )
                        .child(
                            Button::primary("pick-save")
                                .debug_name("pick-save")
                                .disabled(taken == 0)
                                .label(crate::settings::tr("保存为新版本", "Save as new version"))
                                .on_click(cx.listener(|w, _, window, cx| w.save_pick(window, cx))),
                        )
                    })
                    .when(compact, |d| {
                        d.child(self.pick_phone_btn(
                            "pick-all-a",
                            crate::settings::tr("全部采用此版本", "All from this version"),
                            PhoneBtn::Line,
                            false,
                            cx,
                            |w, _, cx| w.pick_take_all(cx),
                        ))
                        .child(self.pick_phone_btn(
                            "pick-all-b",
                            crate::settings::tr("全部保持现状", "All as it is now"),
                            PhoneBtn::Line,
                            false,
                            cx,
                            |w, _, cx| w.pick_clear_all(cx),
                        ))
                    }),
            )
            .when(compact, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px(px(16.))
                        .pt(px(6.))
                        .text_size(px(12.))
                        .text_color(ink3)
                        .child(count_text),
                )
            })
            .child(list)
            .when(compact, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(16.))
                        .pt(px(10.))
                        .pb(px(14.))
                        .border_t_1()
                        .border_color(rule)
                        .child(self.pick_phone_btn(
                            "pick-cancel",
                            crate::settings::tr("取消", "Cancel"),
                            PhoneBtn::Ghost,
                            false,
                            cx,
                            |w, window, cx| w.pick_escape(window, cx),
                        ))
                        .child(self.pick_phone_btn(
                            "pick-preview",
                            crate::settings::tr("预览", "Preview"),
                            PhoneBtn::Line,
                            false,
                            cx,
                            |w, window, cx| w.preview_pick(window, cx),
                        ))
                        .child(div().flex_1())
                        .child(self.pick_phone_btn(
                            "pick-save",
                            crate::settings::tr("保存为新版本", "Save as new version"),
                            PhoneBtn::Pri,
                            taken == 0,
                            cx,
                            |w, window, cx| w.save_pick(window, cx),
                        )),
                )
            })
            .into_any_element()
    }

    /// A 44px phone action button (mockup `.pp-bar`/`.pp-actions`): a
    /// bordered div carrying the same debug name as its desktop Button.
    #[allow(clippy::too_many_arguments, reason = "one button builder call site")]
    fn pick_phone_btn(
        &self,
        name: &'static str,
        label: &'static str,
        kind: PhoneBtn,
        disabled: bool,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Workspace, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let (bg, fg, border) = match kind {
            PhoneBtn::Line => (
                crate::delu_theme::color(crate::delu_theme::Token::Raised),
                Theme::text(),
                Some(crate::delu_theme::color(crate::delu_theme::Token::Rule2)),
            ),
            PhoneBtn::Pri => (
                crate::delu_theme::color(crate::delu_theme::Token::Ink),
                crate::delu_theme::color(crate::delu_theme::Token::Paper),
                Some(crate::delu_theme::color(crate::delu_theme::Token::Ink)),
            ),
            PhoneBtn::Ghost => (
                crate::delu_theme::color(crate::delu_theme::Token::Ink),
                Theme::text_caption(),
                None,
            ),
        };
        let mut d = div()
            .id(name)
            .debug_selector(move || name.to_owned())
            .h(px(44.))
            .flex()
            .items_center()
            .px(px(12.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(fg)
            .when(disabled, |d| d.opacity(0.45))
            .on_click(cx.listener(move |w, _, window, cx| f(w, window, cx)));
        if kind != PhoneBtn::Ghost {
            d = d.bg(bg);
        }
        if let Some(bc) = border {
            d = d.border_1().border_color(bc);
        }
        d.child(label).into_any_element()
    }

    fn pick_hunk_spans(
        &self,
        p: &PickState,
        a_text: &str,
        b_text: &str,
        hunk: &delu_sync::Hunk,
        _fm: bool,
    ) -> AnyElement {
        let taken = p.take_a.contains(&hunk.id);
        let mut d = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(2.));
        if !hunk.b.is_empty() {
            let txt = b_text
                .get(hunk.b.clone())
                .unwrap_or_default()
                .trim_end_matches('\n');
            d = d.child(
                div()
                    .text_size(px(16.))
                    .font_family(crate::theme::PROSE_FONT)
                    .text_color(Theme::text_caption())
                    .line_through()
                    .min_w_0()
                    .child(txt.to_string()),
            );
        }
        if !hunk.a.is_empty() {
            let txt = a_text
                .get(hunk.a.clone())
                .unwrap_or_default()
                .trim_end_matches('\n');
            let mut s = div()
                .text_size(px(16.))
                .font_family(crate::theme::PROSE_FONT)
                .text_color(Theme::text());
            if !taken {
                s = s.underline();
            }
            d = d.child(s.child(txt.to_string()));
        }
        let _ = taken;
        d.into_any_element()
    }

    #[allow(clippy::too_many_arguments, reason = "one span of the pick list")]
    fn pick_span(
        &self,
        p: &PickState,
        a_text: &str,
        b_text: &str,
        sp: &PickSpan,
        ink: Hsla,
        ink3: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match sp {
            PickSpan::Shared(r) => {
                let txt = b_text.get(r.clone()).unwrap_or_default().trim_matches('\n');
                div()
                    .text_size(px(16.))
                    .font_family(crate::theme::PROSE_FONT)
                    .text_color(ink)
                    .min_w_0()
                    .child(txt.to_string())
                    .into_any_element()
            }
            PickSpan::Hunk(idx) => {
                let hunk = &p.hunks.as_slice()[*idx];
                let taken = p.take_a.contains(&hunk.id);
                let hid = hunk.id;
                let block = hunk.block;
                let sentence = hunk.sentence;
                let mut d = div()
                    .id(("pick-hunk", *idx))
                    .debug_selector(move || format!("pick-hunk-{idx}"))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .min_w_0()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |w, _, window, cx| {
                            cx.stop_propagation();
                            w.open_pick_sentence_menu(block, sentence, window, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |w, _, window, cx| {
                            cx.stop_propagation();
                            w.pick_span_clicked(hid, block, sentence, window, cx)
                        }),
                    );
                if !hunk.b.is_empty() {
                    let txt = clean_span(b_text.get(hunk.b.clone()).unwrap_or_default());
                    d = d.child(
                        div()
                            .text_size(px(16.))
                            .font_family(crate::theme::PROSE_FONT)
                            .text_color(ink3)
                            .line_through()
                            .min_w_0()
                            .child(txt),
                    );
                }
                if !hunk.a.is_empty() {
                    let txt = clean_span(a_text.get(hunk.a.clone()).unwrap_or_default());
                    let mut s = div()
                        .text_size(px(16.))
                        .font_family(crate::theme::PROSE_FONT)
                        .text_color(ink)
                        .min_w_0();
                    if !taken {
                        s = s.underline();
                    }
                    d = d.child(s.child(txt));
                }
                d.into_any_element()
            }
        }
    }
}

fn clean_span(s: &str) -> String {
    s.trim_matches('\n').to_string()
}

fn fm_key(a_text: &str, b_text: &str, hunk: &delu_sync::Hunk) -> String {
    let src = if !hunk.b.is_empty() {
        b_text.get(hunk.b.clone()).unwrap_or_default()
    } else {
        a_text.get(hunk.a.clone()).unwrap_or_default()
    };
    let first = src.lines().next().unwrap_or_default();
    match first.split(':').next() {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => "frontmatter".to_string(),
    }
}
