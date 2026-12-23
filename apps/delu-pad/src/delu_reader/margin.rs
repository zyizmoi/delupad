//! Delu's margin: one note per annotation, level with the first underlined line
//! of its quote, nudged down only where two would overlap (design/mockup.html, "marginalia, not
//! cards"). The open note is the one bordered card, with a leader to its text and its actions.

use crate::design::focus::HoldsFocus as _;
use std::collections::HashMap;

use delu_annot::State;
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::bridge::Action;
use super::kinds;
use super::layout::{Want, stack_around};
use super::state::{Card, CommentsTrouble, UndoList, ago, say};

/// The margin column's width this frame (340 on the desktop, 280 to 340 when the window is narrower).
fn margin_w() -> f32 {
    crate::delu_mobile::metrics::margin_w()
}
use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, color, icon};
use crate::editor::view::Editor;
use crate::model::BlockId;
use crate::theme;
use crate::ui::TipExt as _;

/// Vertical space kept between two notes.
const GAP: f32 = 19.;
/// Height assumed for a note not measured yet.
const GUESS: f32 = 90.;
/// Compact notes sit flush with the column (mockup `.mn`); the open card overhangs it by these (left, right).
const INSET: f32 = 0.;
const OVER_L: f32 = 13.;
const OVER_R: f32 = 28.;
/// `.mn`: 13.5 px on 1.42.
const NOTE_LH: f32 = 19.17;
/// Height of the kind row; its middle sits on the middle of the underlined line.
const HEAD: f32 = 20.;
/// A note this young (ms) is arriving: it gets its entrance. Older notes, such as every note of a
/// file that was just opened, are simply there.
const FRESH_MS: i64 = 2_000;
/// New notes this close in time (ms) came from one read: their drift is one arrival (D3).
const READ_MS: i64 = 250;
/// How far above its slot a drifting note's trail bows, px (D3).
const DRIFT_BOW: f32 = 14.;

/// The delays of the notes that drift in from `fresh` (id, creation ms): the first
/// [`crate::design::motion::DRIFT_MAX`] of each read leave [`crate::design::motion::DRIFT_GAP`]
/// apart; later notes of a read, and notes older than [`FRESH_MS`], are simply there. Pure, so the
/// cap and the stagger are tests.
fn drift_delays(fresh: &[(String, i64)], playful: bool) -> HashMap<String, std::time::Duration> {
    if !playful {
        return HashMap::new();
    }
    let mut sorted: Vec<&(String, i64)> = fresh.iter().collect();
    sorted.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    let mut out = HashMap::new();
    let mut group: Option<i64> = None;
    let mut n = 0;
    for (id, at) in sorted {
        match group {
            Some(start) if at - start <= READ_MS => {}
            _ => {
                group = Some(*at);
                n = 0;
            }
        }
        if n < crate::design::motion::DRIFT_MAX {
            out.insert(id.clone(), crate::design::motion::DRIFT_GAP * n as u32);
            n += 1;
        }
    }
    out
}

/// What the open card adds above its first row: border 1 and padding 12.
const LIFT: f32 = 11.5;
/// Left of the card column when the margin is a panel over a narrow window.
const PANEL_LEFT: f32 = 10.;

/// The margin column. Observes the editor so notes follow scrolling and edits.
pub(crate) struct MarginView {
    pub(super) ws: WeakEntity<Workspace>,
    pub(super) editor: Entity<Editor>,
    /// The note the phone sheet showed last, kept so the sheet can be drawn while it slides out.
    last_sheet: std::cell::RefCell<Option<Card>>,
    /// The comments line's height as last painted: the cards make room for
    /// it (it stands where the first card would start).
    line_h: std::rc::Rc<std::cell::Cell<f32>>,
    /// The sideways swipe on the open card (the phone sheet's or the in-flow one).
    pub(super) swipe: std::rc::Rc<std::cell::RefCell<crate::delu_mobile::swipe::SwipeTracker>>,
}

/// What the margin places its cards from besides the editor's follow key: the painted top of
/// every block on screen. A held text drag shifts rows without moving the selection, the scroll or
/// the column, so the key alone would keep a cached card where the rows used to be (web QA 74 N2).
pub(crate) fn bounds_signature(ed: &Editor) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = rustc_hash::FxHasher::default();
    let bounds = ed.block_bounds.borrow();
    for (id, b) in bounds.iter() {
        (id.0, f32::from(b.origin.y).to_bits()).hash(&mut h);
    }
    h.finish()
}

impl MarginView {
    pub(crate) fn new(ws: WeakEntity<Workspace>, editor: Entity<Editor>) -> Self {
        Self {
            ws,
            editor,
            last_sheet: std::cell::RefCell::new(None),
            line_h: std::rc::Rc::new(std::cell::Cell::new(0.)),
            swipe: Default::default(),
        }
    }
}

fn ink(t: Token) -> Hsla {
    delu::color(t)
}

/// Makes `d` the place the card keys are heard from. Only what shows its chips is made one, and
/// a press gives it nothing by itself: `reader_press_card` does, so a second press can shut it.
fn holds_keys<E: InteractiveElement>(d: E, focus: &gpui::FocusHandle) -> E {
    d.holds(focus)
}

/// Whether `block`, not painted this frame, is further down the note than what is.
fn words_below(ed: &Editor, block: Option<u64>, bounds: &HashMap<BlockId, Bounds<Pixels>>) -> bool {
    let (mut seen, mut below, mut found) = (false, false, false);
    ed.core.doc.for_each_block(|b| {
        seen |= bounds.contains_key(&b.id);
        if block == Some(b.id.0) {
            (below, found) = (seen, true);
        }
    });
    found && below
}

/// Whether the open card's keys are heard: the margin holds the focus and no field on a card
/// does. A key chip is drawn only then; while the text or a field has the keys, none is.
pub(super) fn card_keys(r: &super::state::DeluReader, window: &Window, cx: &App) -> bool {
    r.focus.contains_focused(window, cx)
        && !r.reply_field.focus_handle(cx).is_focused(window)
        && !r.note_field.focus_handle(cx).is_focused(window)
}

impl Render for MarginView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(ws) = self.ws.upgrade() else {
            return div().into_any_element();
        };
        let r = &ws.read(cx).reader;
        let (cards, selected, replying) = (r.cards.clone(), r.selected.clone(), r.replying.clone());
        let drafts = r.drafts.clone();
        // the comments hidden with their Undo on offer: when the offer ends, and if it was a deletion
        let undo: Vec<(String, web_time::Instant, bool)> = cx
            .try_global::<UndoList>()
            .into_iter()
            .flat_map(UndoList::running)
            .map(|(id, _, g)| (id.to_owned(), g.until, g.deleted))
            .collect();
        let (fewer, focus, field, heights) = (
            r.fewer,
            r.focus.clone(),
            r.reply_field.clone(),
            r.heights.clone(),
        );
        let (detached, detached_open, sheet_alone, editing, note_field) = (
            r.detached_rows(),
            r.detached_open,
            r.sheet_alone,
            r.editing.clone(),
            r.note_field.clone(),
        );
        // The note whose save failed: its card carries the retry line.
        let failed_note = r.comment_failed.as_ref().map(|(id, _)| id.clone());
        let keys = card_keys(r, window, cx);
        let comments_trouble = r.comments_trouble;
        let card_failed = r.card_failed.clone();
        let composed = r.beside.get();
        let hls = r.highlights.clone();
        // leaving focus mode: the notes fade back over `--dur-medium` (design/motion.md, "Focus mode")
        let epoch = ws.read(cx).chrome_epoch;
        let now = super::clock::now_ms() as i64;
        let has_selection = ws.read(cx).reader_has_selection(cx);
        let flashing = r.detached_hint_until > now.max(0) as u64;
        let hint_id = r.detached_hint_id.clone();
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let ed = self.editor.read(cx);
        let oy = ed.content_origin.get().y;
        let (ml, content) = ed.margin.column.get();
        // The text column's own x glide (`reflow_anim`): the margin follows the prose it anchors,
        // cards and glyph gutter alike, so a re-wrap or a resize carries it with the words.
        let cards_x = ed.reflow_cards_x();
        let bounds = {
            let cur = ed.block_bounds.borrow();
            if cur.is_empty() {
                ed.margin.last_bounds.borrow().clone()
            } else {
                cur.clone()
            }
        };
        let lines = ed.margin.first_lines.borrow().clone();
        // While a run is held the frame's mark can move to another line before
        // the recording canvas publishes `first_lines`. Place the card from
        // the current painted quad so it never lags one frame behind.
        let live: HashMap<String, (f32, f32)> = if ed.text_drag_is_moving() {
            let painted = ed.margin.painted.borrow();
            let block_of: HashMap<&str, u64> = ed
                .margin
                .by_block
                .iter()
                .flat_map(|(b, ms)| ms.iter().map(move |m| (m.ann.as_str(), *b)))
                .map(|(id, b)| (id, ed.mark_painted_block(id).map_or(b, |bid| bid.0)))
                .collect();
            let mut next = HashMap::new();
            for (id, rects) in painted.iter() {
                if let (Some(r), Some(b)) = (
                    rects.iter().min_by(|a, b| {
                        a.top()
                            .partial_cmp(&b.top())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    block_of
                        .get(id.as_str())
                        .and_then(|b| bounds.get(&BlockId(*b))),
                ) {
                    next.insert(
                        id.clone(),
                        (f32::from(r.top() - b.top()), f32::from(r.size.height)),
                    );
                }
            }
            next
        } else {
            HashMap::new()
        };
        // each note wants the top of its quote's first line, else the top of its block
        // A card being written, or holding the keys, stays on screen when its words scroll away
        // or are gone: what has the keys is always what can be seen.
        let pane_h = (f32::from(crate::window_frame::content(window).size.height) - 84.).max(120.);
        let written = |id: &str| editing.as_deref() == Some(id) || replying.as_deref() == Some(id);
        let placed: Vec<(&Card, f32, bool)> = cards
            .iter()
            .filter_map(|c| {
                let held = written(&c.id) || (keys && selected.as_deref() == Some(c.id.as_str()));
                let at = c.block.and_then(|source| {
                    let painted = ed.mark_painted_block(&c.id).unwrap_or(BlockId(source));
                    bounds.get(&painted)
                });
                if at.is_none() && !held {
                    return None;
                }
                let open = selected.as_deref() == Some(c.id.as_str())
                    || replying.as_deref() == Some(c.id.as_str());
                // level with its paragraph (mockup `.mn`: 3 px below the row's top), not with the underlined line
                // the mockup sets the contradiction 9 px higher than the others (`--y:-6px` against 3px)
                let nudge = if c.kind == delu_annot::Kind::Contradiction {
                    9.
                } else {
                    0.
                };
                let want = at.map(|b| {
                    let block_top = f32::from(b.top());
                    let line = live.get(&c.id).or_else(|| lines.get(&c.id));
                    let mark_top = line.map_or(block_top, |(offset, _)| block_top + *offset);
                    mark_top - f32::from(oy) - 1. - nudge - if open { LIFT } else { 0. }
                });
                let want = match want {
                    Some(want) if !held || (want > -HEAD && want < pane_h - HEAD) => want,
                    _ => {
                        let h = heights.borrow().get(&c.id).copied().unwrap_or(GUESS);
                        if words_below(ed, c.block, &bounds) {
                            (pane_h - h).max(0.)
                        } else {
                            0.
                        }
                    }
                };
                Some((c, want, open))
            })
            .collect();
        let used: Vec<(String, f32)> = placed
            .iter()
            .map(|(c, ..)| {
                (
                    c.id.clone(),
                    live.get(&c.id)
                        .or_else(|| lines.get(&c.id))
                        .map_or(0., |l| l.0),
                )
            })
            .collect();
        // phones and tablets: one glyph per note in the gutter beside the text (design-notes 11.4)
        if crate::delu_mobile::metrics::current_shape()
            == crate::delu_mobile::metrics::MarginShape::Gutter
        {
            // The gutter draws no in-flow card, so the room an earlier shape asked the editor to
            // leave under a block is not the page's any more: drop it (and lay the page out).
            if crate::delu_mobile::metrics::inflow().is_some() {
                crate::delu_mobile::metrics::set_inflow(None);
                let editor = self.editor.clone();
                window.on_next_frame(move |_, cx| editor.update(cx, |e, cx| e.relayout(cx)));
            }
            let calm = ws.read(cx).reader.calm;
            return self.gutter_view(
                &cards,
                selected.as_deref(),
                &bounds,
                f32::from(oy),
                (ml, content),
                cards_x,
                (calm, replying.is_some()),
                (editing.clone(), note_field.clone()),
                (field, heights, now),
                (detached.clone(), detached_open, sheet_alone),
                window,
                cx,
            );
        }
        let wants: Vec<Want> = placed
            .iter()
            .map(|(c, top, _)| Want {
                top: *top,
                height: heights.borrow().get(&c.id).copied().unwrap_or(GUESS),
            })
            .collect();
        // the open card keeps its paragraph's level; the others make room (DESIGN.md)
        let open_at = placed.iter().position(|(_, _, open)| *open);
        let tops = stack_around(&wants, GAP, open_at);
        // The comments line stands where the first card would start (a card
        // at the top of the margin, or the first text block when there is
        // none yet), never against the header; the cards below make room for
        // it. Its height is known after the first paint, which asks for the
        // next frame.
        let line_top = tops.first().copied().unwrap_or_else(|| {
            if bounds.is_empty() {
                0.
            } else {
                bounds
                    .values()
                    .map(|b| f32::from(b.top()) - f32::from(oy))
                    .fold(f32::INFINITY, f32::min)
                    .max(0.)
            }
        });
        let line_offset = if comments_trouble == CommentsTrouble::None {
            0.
        } else {
            self.line_h.get() + GAP
        };
        // A new reader note drifts from its sentence into its card (D3), only beside the text
        // column: never over prose. Three per read at most; Off has no drift at all.
        let level = crate::design::motion::level();
        let drifts = if level == crate::design::motion::Level::Playful && composed {
            let fresh: Vec<(String, i64)> = placed
                .iter()
                .filter(|(c, _, open)| {
                    !*open
                        && !c.is_own()
                        && c.state != State::Dismissed
                        && (0..FRESH_MS).contains(&(now - c.at))
                })
                .map(|(c, ..)| (c.id.clone(), c.at))
                .collect();
            drift_delays(&fresh, true)
        } else {
            HashMap::new()
        };
        // the detached box follows the last card in the margin's flow, never over one;
        // past the pane's bottom edge it would be clipped out of sight entirely, leaving
        // a lost note of the author's with no way back on screen, so its resting place
        // stops at the pane's bottom instead (the cards down there are off-screen anyway).
        let foot = detached_top(&tops, &wants)
            .min((pane_h - detached_box_h(detached_open, detached.len())).max(14.));
        let entity = cx.entity();
        // the card column: just right of the text column, or at the panel's left edge
        let calm = ws.read(cx).reader.calm;
        let base = if composed {
            let mut x = ml
                + content
                + if calm {
                    super::state::DELU_GAP
                } else {
                    crate::delu_mobile::metrics::column_gap()
                }
                + f32::from(cards_x);
            // While the column glides (a 1440 to 1280 step, the landing) the card column is
            // still at its old place for a few frames: keep its right edge inside the pane then,
            // rather than letting the card text run past the window (web QA 72 N4). At rest the
            // cards fit by construction, and a frame that has not started gliding keeps the
            // paint it had even where the new window clips it.
            if cards_x != px(0.) {
                let pane = crate::delu_mobile::metrics::pane_w();
                let margin = crate::delu_mobile::metrics::margin_w();
                if pane > 0. && margin > 1. {
                    x = x.min((pane - margin).max(0.));
                }
            }
            x
        } else {
            PANEL_LEFT
        };
        // The position total is the one comment count (yours and Delu's
        // together, PO-FINDINGS 58): the bar, the pill and the card
        // position all count the same set, in document order.
        let live = cards
            .iter()
            .filter(|c| c.state != State::Dismissed && !c.is_draft())
            .count();
        let col = div()
            .id("reader-margin")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(theme::UI_FONT)
            // only a card takes the keys: a press beside the cards leaves them in the text
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_key_down(cx.listener(Self::card_key));
        let prompt = fewer.map(|k| fewer_prompt(k, base, cx).into_any_element());
        let n_live = live;
        let mut seen_live = 0;
        let cards_el = placed
            .iter()
            .zip(tops)
            .map(|((c, _, open), top)| {
                let strip = undo.iter().find(|(i, ..)| *i == c.id);
                let strip_end = strip.map(|(_, end, _)| *end);
                let deleted = strip.is_some_and(|(.., d)| *d);
                // a note field open on it (in another window) keeps its words on screen
                let dismissed = strip.is_some()
                    && c.state == State::Dismissed
                    && editing.as_deref() != Some(c.id.as_str());
                let open = *open && !dismissed;
                if c.state != State::Dismissed && !c.is_draft() {
                    seen_live += 1;
                }
                // a comment not yet sent is no position among the comments
                let at = if c.is_draft() {
                    (0, 0)
                } else {
                    (seen_live, n_live)
                };
                let measure = {
                    let (heights, id, entity) = (heights.clone(), c.id.clone(), entity.clone());
                    canvas(
                        move |b, window, _| {
                            let h = f32::from(b.size.height);
                            if heights
                                .borrow()
                                .get(&id)
                                .is_none_or(|old| (old - h).abs() > 0.5)
                            {
                                heights.borrow_mut().insert(id.clone(), h);
                                let entity = entity.clone();
                                window.on_next_frame(move |_, cx| {
                                    entity.update(cx, |_, cx| cx.notify())
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                };
                let writing = written(&c.id);
                if calm && !writing {
                    // focus mode: a pinned note keeps only its glyph, level with its line
                    return div()
                        .absolute()
                        .top(px(top))
                        .left(px(base))
                        .child(glyph(c))
                        .into_any_element();
                }
                let body = if dismissed {
                    // the strip fades in as the card fades out (the ghost below), and fades out over
                    // its last EXIT before the 8 s undo window ends (one timer, glue.rs)
                    let exit = crate::design::motion::EXIT;
                    let tail = strip_end.map(|end| {
                        let left = end.saturating_duration_since(crate::clock::now());
                        1. - (left.as_secs_f32() / exit.as_secs_f32()).min(1.)
                    });
                    crate::design::motion::arrive(
                        format!("mn-dismissed-{}", c.id),
                        gone_strip(&c.id, deleted, cx)
                            .ml(px(INSET))
                            .w(px(margin_w() - 2. * INSET)),
                    )
                    .over(exit)
                    .leave_if(tail.filter(|p| *p > 0.))
                    .into_any_element()
                } else if c.is_own() {
                    own_card(
                        c,
                        open,
                        keys,
                        editing.as_deref() == Some(c.id.as_str()),
                        failed_note.as_deref() == Some(c.id.as_str()),
                        card_failed_text(&card_failed, &c.id),
                        hls.iter().any(|h| h.quote == c.quote),
                        drafts.get(&c.id).cloned(),
                        note_field.clone(),
                        now,
                        cx,
                    )
                    .into_any_element()
                } else {
                    card(
                        c,
                        open,
                        keys,
                        replying.as_deref() == Some(c.id.as_str()),
                        drafts.get(&c.id).cloned(),
                        card_failed_text(&card_failed, &c.id),
                        field.clone(),
                        at,
                        now,
                        drifts.get(&c.id).is_some_and(|d| d.is_zero()),
                        cx,
                    )
                    .into_any_element()
                };
                // design/motion.md, "Margin cards": an opening card rises 4 px into place (its words were on
                // screen, so they start half seen); a note that just arrived comes 4 px out of the margin's
                // edge, a beat after its underline starts. Neighbours never animate.
                let body = if open && !dismissed && !c.is_own() {
                    crate::design::motion::arrive(format!("mn-open-{}", c.id), body)
                        .from(0., crate::design::motion::SHIFT_S)
                        .seen(0.5)
                        .spring(0.70)
                        .over(crate::design::motion::CARD)
                        .into_any_element()
                } else if !c.is_own() && !dismissed && (0..FRESH_MS).contains(&(now - c.at)) {
                    if let Some(delay) = drifts.get(&c.id).copied() {
                        // Drift from the sentence's line, never over the text column (D3). The
                        // note is laid out in its slot and only its paint moves.
                        let line = lines.get(&c.id).map_or(0., |l| l.0);
                        let block = c.block.and_then(|b| bounds.get(&BlockId(b)));
                        let (start, control) = drift_arc(top, block, f32::from(oy), line);
                        drift(
                            format!("mn-drift-{}", c.id),
                            body,
                            start,
                            control,
                            delay,
                            kinds::style(c.kind).hue().line,
                        )
                        .into_any_element()
                    } else if level == crate::design::motion::Level::Gentle {
                        // Gentle: the note fades in place, 4 px, 80 ms after its underline.
                        crate::design::motion::arrive(format!("mn-new-{}", c.id), body)
                            .from(crate::design::motion::SHIFT_S, 0.)
                            .after(std::time::Duration::from_millis(80))
                            .over(crate::design::motion::CARD)
                            .into_any_element()
                    } else {
                        // Off, and a fourth note of one read at Playful: it is simply there.
                        body
                    }
                } else {
                    body
                };
                let body = if epoch > 0 && !c.is_own() && !dismissed {
                    crate::design::motion::arrive(format!("mn-calm-{}-{epoch}", c.id), body)
                        .over(crate::design::motion::CARD)
                        .into_any_element()
                } else {
                    body
                };
                // Close: the open card's surface does not vanish, it fades out over EXIT above the plain note
                let shut = (!c.is_own())
                    .then(|| {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::hash::DefaultHasher::new();
                        ("shut", &c.id).hash(&mut h);
                        crate::design::motion::presence(
                            "mn-shut",
                            h.finish(),
                            open && !dismissed,
                            window,
                        )
                        .leaving()
                    })
                    .flatten()
                    .filter(|_| !dismissed && !open)
                    .map(|p| {
                        let was = card(
                            c,
                            true,
                            false,
                            false,
                            drafts.get(&c.id).cloned(),
                            None,
                            field.clone(),
                            at,
                            now,
                            false,
                            cx,
                        );
                        div()
                            .absolute()
                            .top_0()
                            .left(px(-OVER_L))
                            .w(px(margin_w() + OVER_L + OVER_R))
                            .child(
                                crate::design::motion::arrive(format!("mn-shut-{}", c.id), was)
                                    .leave(p),
                            )
                    });
                // Dismiss or Delete: the card does not vanish, it fades out over EXIT while the strip fades in (design/motion.md, "Margin cards")
                let ghost = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::hash::DefaultHasher::new();
                    c.id.hash(&mut h);
                    crate::design::motion::presence("dismiss", h.finish(), !dismissed, window)
                        .leaving()
                }
                .map(|p| {
                    let old = if c.is_own() {
                        own_card(
                            c,
                            false,
                            false,
                            false,
                            false,
                            None,
                            hls.iter().any(|h| h.quote == c.quote),
                            None,
                            note_field.clone(),
                            now,
                            cx,
                        )
                        .into_any_element()
                    } else {
                        card(
                            c,
                            false,
                            false,
                            false,
                            drafts.get(&c.id).cloned(),
                            None,
                            field.clone(),
                            at,
                            now,
                            false,
                            cx,
                        )
                        .into_any_element()
                    };
                    div().absolute().top_0().left_0().w_full().child(
                        crate::design::motion::arrive(format!("mn-ghost-{}", c.id), old).leave(p),
                    )
                });
                // focus mode leaves no column: the card being written stays inside the window
                let base = if calm {
                    let pane = crate::delu_mobile::metrics::pane_w();
                    base.min((pane - margin_w() - OVER_R).max(0.))
                } else {
                    base
                };
                // the card keys are heard only from a card that shows its chips
                let chips = open
                    && !dismissed
                    && !(c.is_own() && editing.as_deref() == Some(c.id.as_str()));
                div()
                    .debug_selector({
                        let id = c.id.clone();
                        move || format!("mn-card-{id}")
                    })
                    .when(chips, |d| holds_keys(d, &focus))
                    .absolute()
                    .top(px(top + line_offset))
                    .left(px(if open && !c.is_own() {
                        base - OVER_L
                    } else {
                        base
                    }))
                    .w(px(margin_w() + if open { OVER_L + OVER_R } else { 0. }))
                    .child(
                        div()
                            .relative()
                            .child(body)
                            .children(ghost)
                            .children(shut)
                            .child(measure)
                            .when(open && !dismissed && composed, |d| {
                                d.child(leader(c, lh_mid()))
                            }),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        // Where each note's block stood when this frame was built: the editor may scroll or lay out again
        // after it (a reload puts the note back where it was left), which would leave the notes behind.
        let stood: Vec<(BlockId, f32)> = placed
            .iter()
            .filter_map(|(c, ..)| {
                let id = BlockId(c.block?);
                Some((id, f32::from(bounds.get(&id)?.top())))
            })
            .collect();
        // Once this frame is painted, a note whose line moved asks for another frame; the first
        // line of each quote is only known after the editor has painted it.
        let watch = {
            let (editor, editor2, entity) =
                (self.editor.clone(), self.editor.clone(), entity.clone());
            canvas(
                move |_, window, cx| {
                    let ed = editor.read(cx);
                    let cur = ed.block_bounds.borrow();
                    if cur.is_empty() {
                        return;
                    }
                    *ed.margin.last_bounds.borrow_mut() = cur.clone();
                    let _ = window;
                },
                move |_, _, window, cx| {
                    let ed = editor2.read(cx);
                    let painted = ed.margin.painted.borrow();
                    if painted.is_empty() {
                        return;
                    }
                    let blocks = ed.block_bounds.borrow();
                    let block_of: HashMap<&str, u64> = ed
                        .margin
                        .by_block
                        .iter()
                        .flat_map(|(b, ms)| ms.iter().map(move |m| (m.ann.as_str(), *b)))
                        .map(|(id, b)| (id, ed.mark_painted_block(id).map_or(b, |bid| bid.0)))
                        .collect();
                    let mut next: HashMap<String, (f32, f32)> = HashMap::new();
                    for (id, rects) in painted.iter() {
                        let Some(r) = rects.iter().min_by(|a, b| {
                            a.top()
                                .partial_cmp(&b.top())
                                .unwrap_or(std::cmp::Ordering::Equal)
                        }) else {
                            continue;
                        };
                        let Some(b) = block_of
                            .get(id.as_str())
                            .and_then(|b| blocks.get(&BlockId(*b)))
                        else {
                            continue;
                        };
                        next.insert(
                            id.clone(),
                            (f32::from(r.top() - b.top()), f32::from(r.size.height)),
                        );
                    }
                    let shifted = stood.iter().any(|(id, top)| {
                        blocks
                            .get(id)
                            .is_some_and(|b| (f32::from(b.top()) - top).abs() > 0.5)
                    });
                    drop((painted, blocks));
                    let moved = shifted
                        || next.len() != used.len()
                        || used
                            .iter()
                            .any(|(id, off)| next.get(id).is_none_or(|n| (n.0 - off).abs() > 0.5));
                    *ed.margin.first_lines.borrow_mut() = next;
                    if moved {
                        let entity = entity.clone();
                        window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        // focus mode with nothing pinned shows the card being written and nothing else
        let tucked = calm && !cards.iter().any(|c| c.state == State::Pinned);
        let detached_el = (!detached.is_empty() && !tucked).then(|| {
            detached_section(
                &detached,
                detached_open,
                selected.clone(),
                &focus,
                keys,
                has_selection,
                flashing,
                hint_id.clone(),
                compact,
                card_failed.as_ref().map(|(id, _)| id.clone()),
                (base, foot),
                cx,
            )
        });
        // Opening the comments failed, or a change to them could not be
        // saved: one plain line where the comments are, with Try again —
        // never a toast per event. The sentence is the one that is true.
        let open_failed_el = comments_trouble.sentence().map(|sentence| {
            let name = comments_trouble.name().unwrap_or("comments-open-failed");
            let line_h = self.line_h.clone();
            let entity = cx.entity();
            let measure = canvas(
                move |b, window, _| {
                    let h = f32::from(b.size.height);
                    if (line_h.get() - h).abs() > 0.5 {
                        line_h.set(h);
                        let entity = entity.clone();
                        window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            div()
                .id(name)
                .debug_selector(move || name.into())
                .mt(px(line_top))
                .ml(px(base))
                .w(px(margin_w()))
                .relative()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink2))
                        .child(sentence),
                )
                .child(
                    Button::outline(format!("{name}-retry"))
                        .when(cfg!(test), |b| {
                            let name = name.to_owned();
                            b.debug_selector(move || format!("{name}-retry"))
                        })
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let _ = this
                                .ws
                                .update(cx, |w, cx| w.reader_retry_comments_open(window, cx));
                        })),
                )
                .child(measure)
        });
        col.child(watch)
            .children(prompt)
            .children(open_failed_el)
            .children(cards_el)
            .children(detached_el)
            .into_any_element()
    }
}

impl MarginView {
    /// The keys of the card or Detached entry that has them: heard only from what is drawn
    /// with chips, in the margin column or the phone's sheet.
    fn card_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let this = self;
        let m = ev.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        let Some(ws) = this.ws.upgrade() else { return };
        let id = ws.read(cx).reader.selected.clone();
        // typing in a note or reply field is not a command
        if !card_keys(&ws.read(cx).reader, window, cx) {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let Some(id) = id else {
            return;
        };
        // a detached note of the author's: R re-attaches it to the
        // selection, D deletes it — the same letters a card answers
        // to in the margin, no new chord (R cannot begin a reply
        // here: the words it answered are gone).
        if ws.read(cx).reader.detached.iter().any(|d| d.id == id) {
            let ids = ws
                .read(cx)
                .reader
                .detached
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.all_ids())
                .unwrap_or_default();
            ws.update(cx, |w, cx| {
                match key {
                    "r" => w.reader_reattach_all(&ids, window, cx),
                    "d" | "backspace" | "delete" => w.reader_delete_all(&ids, cx),
                    "escape" => w.reader_select(None, window, cx),
                    _ => (),
                }
                w.reader_hand_back_keys(window, cx);
            });
            cx.stop_propagation();
            return;
        }
        // a note of the author's: E rewrites it, D deletes it (A, P, R are for the reader's)
        if ws
            .read(cx)
            .reader
            .cards
            .iter()
            .any(|c| c.id == id && c.is_own())
        {
            ws.update(cx, |w, cx| {
                match key {
                    "e" => w.reader_edit_note(&id, window, cx),
                    "d" | "backspace" | "delete" => w.reader_delete(&id, cx),
                    "escape" => w.reader_select(None, window, cx),
                    _ => (),
                }
                w.reader_hand_back_keys(window, cx);
            });
            cx.stop_propagation();
            return;
        }
        ws.update(cx, |w, cx| {
            match key {
                "a" => w.reader_act(&id, Action::Accept, cx),
                "d" => w.reader_act(&id, Action::Dismiss, cx),
                "p" => w.reader_act(&id, Action::Pin, cx),
                "r" => w.reader_begin_reply(&id, window, cx),
                "escape" => w.reader_select(None, window, cx),
                _ => (),
            }
            w.reader_hand_back_keys(window, cx);
        });
        cx.stop_propagation();
    }

    /// The glyph gutter: each note's kind tile at the top of its block, a 48 px hit area (design-notes 11.4).
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn gutter_view(
        &self,
        cards: &[Card],
        selected: Option<&str>,
        bounds: &HashMap<BlockId, Bounds<Pixels>>,
        oy: f32,
        (ml, content): (f32, f32),
        cards_x: Pixels,
        (calm, replying): (bool, bool),
        (editing_note, note_field): (Option<String>, Entity<crate::input::TextField>),
        (field, heights, now): (
            Entity<crate::input::TextField>,
            std::rc::Rc<std::cell::RefCell<HashMap<String, f32>>>,
            i64,
        ),
        (detached, detached_open, sheet_alone): (Vec<super::state::Detached>, bool, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text_right = ml + content;
        use crate::delu_mobile::gutter::{
            GlyphKind, GutterItem, HIT, TILE, glyph_gutter, width_for,
        };
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let (width, gap, nudge) = (
            width_for(compact),
            if compact { 0. } else { 8. },
            if compact { 1. } else { 2. },
        );
        let mut items: Vec<(f32, usize, GutterItem)> = cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.state != State::Dismissed)
            .filter(|(_, c)| !calm || c.state == State::Pinned)
            .filter_map(|(n, c)| {
                let b = bounds.get(&BlockId(c.block?))?;
                let y = f32::from(b.top()) - oy + nudge;
                let kind = if c.is_own() {
                    GlyphKind::Own
                } else {
                    GlyphKind::Reader(c.kind)
                };
                Some((
                    y,
                    n,
                    GutterItem {
                        id: c.id.clone(),
                        y,
                        kind,
                        selected: selected == Some(c.id.as_str()),
                    },
                ))
            })
            .collect();
        items.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
        let items: Vec<GutterItem> = items.into_iter().map(|i| i.2).collect();
        // One modal layer at a time: while the consent sheet is up (QA 50 P2-3 opened a card's
        // sheet over its Turn on Delu and Not now) the phone sheet is not drawn at all.
        let consent_up = crate::delu_consent::is_open(cx, self.ws.entity_id());
        let ws = self.ws.clone();
        // no card here shows chips: a glyph opens its card and the keys stay in the text
        let pick = std::rc::Rc::new(move |id: &str, window: &mut Window, cx: &mut App| {
            let id = id.to_owned();
            let _ = ws.update(cx, |w, cx| {
                w.dismiss_soft_keyboard(window, cx);
                if w.reader.selected.as_deref() == Some(id.as_str()) {
                    w.reader_select(None, window, cx)
                } else {
                    w.reader_show(id, window, cx)
                }
            });
        });
        // the card whose field is open is the one drawn, so the field is never off screen
        let open = editing_note
            .as_deref()
            .or(selected)
            .and_then(|id| cards.iter().position(|c| c.id == id))
            .map(|i| &cards[i]);
        // focus mode shows only the card being written
        let writing = open.is_some_and(|c| {
            editing_note.as_deref() == Some(c.id.as_str())
                || (replying && selected == Some(c.id.as_str()))
        });
        let shown = !calm || writing;
        // The sheet's tabs and "n of m" count every comment, yours included,
        // in document order: the same set the bar and the pill count
        // (PO-FINDINGS 58). Your own comment is a tab like any other, so
        // opening yours never changes the total under the other tabs.
        let live: Vec<&Card> = cards
            .iter()
            .filter(|c| c.state != State::Dismissed && !c.is_draft())
            .collect();
        // the phone sheet stays alive for its exit (design/motion.md, "Phone bottom sheet")
        let sheet_now = compact && shown;
        let pres = crate::design::motion::presence(
            "sheet",
            0,
            open.is_some() && sheet_now && !consent_up,
            window,
        );
        if let (Some(c), true) = (open, sheet_now) {
            let mut last = self.last_sheet.borrow_mut();
            if last.as_ref() != Some(c) {
                *last = Some(c.clone());
            }
        }
        let ghost = pres
            .leaving()
            .and_then(|_| self.last_sheet.borrow().clone());
        let leaving = pres.leaving();
        // One transient layer at a time (QA3/F14): while the drawer is up the sheet is not
        // drawn at all, not even its exit ghost — the drawer slides in over a sheet that
        // opening it already closed, so the two never paint together.
        let drawer_up = compact && self.ws.upgrade().is_some_and(|w| w.read(cx).mobile.drawer);
        let comments_trouble = self
            .ws
            .upgrade()
            .map(|w| w.read(cx).reader.comments_trouble)
            .unwrap_or(CommentsTrouble::None);
        let layer = if (consent_up || drawer_up) && compact {
            None
        } else {
            open.filter(|_| shown)
                .or(ghost.as_ref().filter(|_| !sheet_alone))
                .map(|c| {
                    self.touch_open(
                        c,
                        &live,
                        bounds,
                        oy,
                        (ml, content, width + gap),
                        replying,
                        field,
                        editing_note.as_deref() == Some(c.id.as_str()),
                        note_field.clone(),
                        (&detached, detached_open),
                        heights,
                        now,
                        leaving,
                        window,
                        cx,
                    )
                })
                .or_else(|| {
                    // No living card to open the sheet on: the pill asked for the
                    // sheet alone, its top the bar's sentence and under it the
                    // Detached list, if any.
                    (sheet_alone && !calm)
                        .then(|| self.sheet_alone(&detached, detached_open, window, cx))
                })
        };
        let inflow = layer.as_ref().and_then(|l| l.inflow);
        if crate::delu_mobile::metrics::inflow() != inflow {
            // the editor leaves the card its room on its next layout
            crate::delu_mobile::metrics::set_inflow(inflow);
            let editor = self.editor.clone();
            window.on_next_frame(move |_, cx| editor.update(cx, |e, cx| e.relayout(cx)));
        }
        // A failed open or save of the comments, folded to the gutter: the line is in the
        // sheet, so the marker over the glyphs carries the state (DESIGN.md §1) in the
        // worried Delu mark every other failed state uses. No words of its own; its name
        // and tooltip are the line's sentence, for a reader who cannot see the face.
        let trouble = comments_trouble != CommentsTrouble::None;
        let open_comments = {
            let ws = self.ws.clone();
            let first_card = cards.first().map(|c| c.id.clone());
            move |window: &mut Window, cx: &mut App| {
                let first = first_card.clone();
                let _ = ws.update(cx, |w, cx| match first {
                    // the card opened on the marker shows the line itself
                    Some(id) => w.reader_show(id, window, cx),
                    None => w.reader_toggle_notes(window, cx),
                });
            }
        };
        // The marker is chrome over the gutter, never a row of it: a tile keeps its
        // paragraph's top. Only at the page's top does a tile that would sit under the
        // marker move, by the gutter's own stacking rule.
        let at_top = self.editor.read(cx).page.scroll_top_px() <= px(0.5);
        let below_marker = (trouble && at_top).then_some((HIT - TILE) / 2.);
        div()
            .id("reader-margin")
            .absolute()
            .inset_0()
            .overflow_hidden()
            // the sheet's Detached entries answer their keys as the column's do
            .on_key_down(cx.listener(Self::card_key))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(text_right + gap + f32::from(cards_x)))
                    .h_full()
                    .child(glyph_gutter(&items, width, below_marker, pick))
                    .when(trouble, |d| {
                        let sentence = comments_trouble.sentence().unwrap_or_default();
                        let marker = crate::design::focus::control(
                            div()
                                .id("comments-trouble")
                                .debug_selector(|| "comments-trouble".into())
                                .role(Role::Button)
                                .aria_label(sentence)
                                .tip(sentence, None)
                                .absolute()
                                .top_0()
                                .left(px((width - HIT) / 2.))
                                .w(px(HIT))
                                .h(px(HIT))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, window, cx| open_comments(window, cx)),
                            6.,
                            false,
                            false,
                            false,
                            window,
                            cx,
                        );
                        d.child(
                            marker.child(
                                div()
                                    .size(px(TILE))
                                    .rounded(px(6.))
                                    .bg(delu::color(Token::Paper3))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(
                                        crate::delu_face::mark(true),
                                        16.,
                                        ink(Token::Ink),
                                    )),
                            ),
                        )
                    }),
            )
            .children(layer.map(|l| l.el))
            .into_any_element()
    }
}

/// A note's words with `*emphasis*` set in italics (the mockup's "ITE *Parking Generation* surveys").
///
/// This is the only styling the margin adds to model text. [`emphasis`] is where that is decided:
/// never an underline, a colour or a link, and the schemes of any URL are already dropped when the
/// reply is stored (`delu_ai::strip_url_schemes`), so nothing model-written can become a link.
pub(super) fn italics(s: &str) -> StyledText {
    let (plain, marks) = emphasis(s);
    StyledText::new(plain).with_highlights(marks)
}

/// Splits `*emphasis*` into the plain text and its italic byte ranges. The one style the margin
/// gives model text: everything else is drawn as it came.
fn emphasis(s: &str) -> (String, Vec<(std::ops::Range<usize>, HighlightStyle)>) {
    let (mut plain, mut marks) = (String::new(), Vec::new());
    for (i, part) in s.split('*').enumerate() {
        if i % 2 == 1 && !part.is_empty() {
            marks.push((
                plain.len()..plain.len() + part.len(),
                HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                },
            ));
        }
        plain.push_str(part);
    }
    (plain, marks)
}

/// Where the leader meets the open card, from its top: the middle of the kind row, which the
/// lift put on the middle of the underlined line.
fn lh_mid() -> f32 {
    23.
}

/// The 2 px leader from the text to the open note.
fn leader(c: &Card, y: f32) -> Div {
    let gap = crate::delu_mobile::metrics::column_gap();
    let line = if c.is_own() {
        ink(Token::HlEdge)
    } else {
        kinds::style(c.kind).hue().line
    };
    div()
        .absolute()
        .top(px(y))
        .left(px(-(gap - 10.)))
        .w(px(gap - 10.))
        .h(px(2.))
        .bg(line)
}

/// Where a drifting note starts and the curve it follows (D3), relative to its slot: from the
/// underlined line's height, at the text column's right edge (never over prose), and never longer
/// than [`crate::design::motion::DRIFT_REACH`].
fn drift_arc(
    slot_top: f32,
    block: Option<&Bounds<Pixels>>,
    oy: f32,
    line: f32,
) -> (Point<Pixels>, Point<Pixels>) {
    let anchor_y = block.map_or(slot_top, |b| f32::from(b.top()) - oy + line);
    let dx =
        -((crate::delu_mobile::metrics::column_gap() - 4.).min(crate::design::motion::DRIFT_REACH));
    let dy = (anchor_y - 10. - slot_top).clamp(
        -crate::design::motion::DRIFT_REACH,
        crate::design::motion::DRIFT_REACH,
    );
    (
        point(px(dx), px(dy)),
        point(px(dx / 2.), px(dy / 2. - DRIFT_BOW)),
    )
}

/// A new margin note drifting from the sentence it marks into its slot (D3): the card is laid out
/// in its slot from the first frame, so nothing re-measures; only its paint is offset, along a
/// quadratic whose end is the slot. The 2 px trail is one path, gone as the note lands. It asks for
/// frames only while it moves, and none after it has settled.
struct Drift {
    id: ElementId,
    child: Option<AnyElement>,
    /// Both relative to the slot, px.
    start: Point<Pixels>,
    control: Point<Pixels>,
    delay: std::time::Duration,
    /// The paint offset this frame.
    now: Point<Pixels>,
    moving: bool,
    /// 0 at the sentence, 1 in the slot.
    t: f32,
    trail: Hsla,
}

fn drift(
    id: impl Into<ElementId>,
    child: impl IntoElement,
    start: Point<Pixels>,
    control: Point<Pixels>,
    delay: std::time::Duration,
    trail: Hsla,
) -> Drift {
    Drift {
        id: id.into(),
        child: Some(child.into_any_element()),
        start,
        control,
        delay,
        now: point(px(0.), px(0.)),
        moving: true,
        t: 0.,
        trail,
    }
}

/// The point `t` (0 to 1) of the way from `start` to the slot, shaped by `control`.
fn drift_point(start: Point<Pixels>, control: Point<Pixels>, t: f32) -> (f32, f32) {
    let t = t.clamp(0., 1.);
    let u = 1. - t;
    (
        u * u * f32::from(start.x) + 2. * u * t * f32::from(control.x),
        u * u * f32::from(start.y) + 2. * u * t * f32::from(control.y),
    )
}

impl Element for Drift {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let delay = self.delay;
        let (t, moving) = if let Some(gid) = global_id {
            window.with_element_state(gid, |start: Option<web_time::Instant>, _| {
                let start = start.unwrap_or_else(crate::clock::now);
                let age = crate::design::motion::since(start);
                let t = (age.saturating_sub(delay).as_secs_f32()
                    / crate::design::motion::DRIFT.as_secs_f32())
                .clamp(0., 1.);
                ((t, t < 1.), start)
            })
        } else {
            (0., true)
        };
        self.t = t;
        self.moving = moving || crate::design::motion::frozen();
        if self.moving {
            window.request_animation_frame();
        }
        let (x, y) = drift_point(self.start, self.control, crate::design::motion::ease_out(t));
        self.now = point(px(x), px(y));
        match self.child.take() {
            Some(mut child) => (child.request_layout(window, cx), Some(child)),
            None => (window.request_layout(Style::default(), [], cx), None),
        }
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        window.with_element_offset(self.now, |window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(child) = child else { return };
        // the trail from the sentence to the note, 2 px, gone as the note lands
        let alpha = (1. - self.t).clamp(0., 1.);
        if alpha > 0. && crate::design::motion::playful() {
            let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(at(f32::from(self.start.x), f32::from(self.start.y)));
            path.curve_to(
                at(f32::from(self.now.x), f32::from(self.now.y)),
                at(f32::from(self.control.x), f32::from(self.control.y)),
            );
            if let Ok(path) = path.build() {
                window.paint_path(path, self.trail.opacity(alpha));
            }
        }
        child.paint(window, cx);
    }
}

fn glyph(c: &Card) -> Div {
    let hue = kinds::style(c.kind).hue();
    div()
        .flex_none()
        .size(px(HEAD))
        .rounded(px(6.))
        .bg(hue.tint)
        .flex()
        .items_center()
        .justify_center()
        .child(icon(kinds::style(c.kind).glyph, 14., hue.ink))
}

/// Kind tile, kind label (kind hue), fallacy name (ink-3), and at the end the position, the
/// number of replies, or the pin.
fn label_row(c: &Card, open: bool, pos: (usize, usize)) -> Div {
    let hue = kinds::style(c.kind).hue();
    let small = |t: Token| {
        div()
            .text_size(px(12.5))
            .line_height(px(HEAD))
            .text_color(ink(t))
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(HEAD))
        .child(glyph(c))
        .child(
            small(Token::Ink)
                .font_weight(FontWeight(650.))
                .text_color(hue.ink)
                .child(c.label),
        )
        .when_some(c.sub_label(), |d, f| {
            d.child(small(Token::Ink3).font_weight(FontWeight::MEDIUM).child(f))
        })
        .when(c.state == State::Uncertain && open, |d| {
            d.child(
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(ink(Token::Rule2))
                    .px(px(7.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .child(crate::settings::tr("不确定位置", "Not sure where")),
            )
        })
        .when(c.state == State::Uncertain && !open, |d| {
            d.child(
                small(Token::Ink3).child(crate::settings::tr("· 不确定位置", "· not sure where")),
            )
        })
        .when(c.state == State::Stale && open, |d| {
            d.child(
                div()
                    .rounded_full()
                    .border_1()
                    .border_color(ink(Token::Rule2))
                    .px(px(7.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .child(crate::settings::tr("文字已改动", "text changed")),
            )
        })
        .when(c.state == State::Stale && !open, |d| {
            d.child(small(Token::Ink3).child(crate::settings::tr("· 文字已改动", "· text changed")))
        })
        .child(div().flex_1())
        .when(open && pos.1 > 1, |d| {
            d.child(small(Token::Ink3).child(format!("{} of {}", pos.0, pos.1)))
        })
        .when(!open && !c.thread.is_empty(), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(13.))
                    .text_color(ink(Token::Ink3))
                    .child(icon("dl-reply", 14., ink(Token::Ink3)))
                    .child(c.thread.len().to_string()),
            )
        })
        .when(c.state == State::Accepted, |d| {
            d.child(icon("check", 14., hue.ink))
        })
        .when(c.state == State::Pinned, |d| {
            d.child(icon("pin-tack", 14., ink(Token::Ink3)))
        })
}

/// The line a card whose last action could not be saved carries (L4): the
/// comment field's wording with its retry hint while a reply field is open
/// on the card, plain "Not saved." for button actions (the button is the retry).
fn card_failed_text(failed: &Option<(String, bool)>, id: &str) -> Option<String> {
    let (failed_id, field_open) = failed.as_ref()?;
    if failed_id != id {
        return None;
    }
    Some(if *field_open {
        format!(
            "Not saved. {} to try again \u{b7} Esc cancels",
            crate::shortcuts::keys("\u{21b5}")
        )
    } else {
        "Not saved.".to_string()
    })
}

fn card(
    c: &Card,
    open: bool,
    keys: bool,
    replying: bool,
    draft: Option<String>,
    failed_line: Option<String>,
    field: Entity<crate::input::TextField>,
    pos: (usize, usize),
    now: i64,
    drifting_first: bool,
    cx: &mut Context<MarginView>,
) -> impl IntoElement {
    let id = c.id.clone();
    let id_hover = c.id.clone();
    let text = |s: String, t: Token| {
        div()
            .text_size(px(13.5))
            .line_height(px(NOTE_LH))
            .text_color(ink(t))
            .child(italics(&s))
    };
    let base = div()
        .id(SharedString::from(format!("note-{}", c.id)))
        .flex()
        .flex_col()
        .gap(px(5.))
        .cursor_default()
        .text_size(px(13.5))
        .line_height(px(NOTE_LH))
        // tests: the first note of a read, for the drift's start/middle/end frames
        .when(cfg!(test) && drifting_first, |d| {
            d.debug_selector(|| "margin-drift-note".into())
        })
        // A card is not the text: the editor's block menu must not open from the margin. The card
        // has no context menu of its own (DESIGN.md §7: its actions are in the open card).
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            let id = id_hover.clone();
            let _ = this
                .ws
                .update(cx, |w, cx| w.reader_hover_card(over.then_some(id), cx));
        }))
        // a press here must not reach the editor underneath: the caret stays where it was
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| {
            let _ = this
                .ws
                .update(cx, |w, cx| w.reader_press_card(&id, window, cx));
        }))
        .child(label_row(c, open, pos));
    // A half-typed reply waits in its card, in the field's own box; a press opens the field on it.
    // The box of a comment not yet sent is the card's own: a press on it opens that comment's field
    // (the card's press), not a reply.
    let unsent = c.is_draft();
    let waiting = draft.filter(|_| !replying).map(|words| {
        let id = c.id.clone();
        draft_box(words)
            .id(SharedString::from(format!("draft-{}", c.id)))
            .debug_selector(|| "reply-draft".into())
            .when(!unsent, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let id = id.clone();
                    let _ = this
                        .ws
                        .update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
                }))
            })
    });
    if !open {
        // closed: marginalia, no box
        let mut col = div().flex().flex_col().gap(px(2.));
        for (i, src) in c.sources.iter().enumerate() {
            col = col.child(source_block(c, i, src, true, cx));
        }
        let shown = if c.body.is_empty() {
            c.question.clone().unwrap_or_default()
        } else {
            c.body.clone()
        };
        if !shown.is_empty() {
            col = col.child(div().pl(px(28.)).child(text(
                shown,
                if matches!(c.state, State::Uncertain | State::Stale) {
                    Token::Ink3
                } else {
                    Token::Ink2
                },
            )));
        }
        col = col.children(waiting.map(|d| div().pl(px(28.)).child(d)));
        return base
            .ml(px(INSET))
            .w(px(margin_w() - 2. * INSET))
            .py(px(2.))
            // Closed cards are not dimmed: --ink-3 on --well is 5.3:1 light / 5.5:1 dark
            // (DESIGN.md margin states + §3 token table). A 0.9 fade dropped light to 4.32:1.
            .child(col);
    }
    let mut col = div().pl(px(28.)).flex().flex_col().gap(px(6.));
    // a contradiction reads: the earlier claim in its block, then the question (the label is its title)
    let contra = c.kind == delu_annot::Kind::Contradiction;
    if contra {
        for (i, src) in c.sources.iter().enumerate() {
            col = col.child(source_block(c, i, src, false, cx));
        }
    }
    if c.state == State::Uncertain
        && let Some(h) = &c.hint
    {
        col = col.child(
            div()
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(ink(Token::Ink3))
                .child(h.clone()),
        );
    }
    if !c.body.is_empty() {
        col = col.child(text(
            c.body.clone(),
            if matches!(c.state, State::Uncertain | State::Stale) {
                Token::Ink2
            } else {
                Token::Ink
            },
        ));
    }
    if !contra {
        for (i, src) in c.sources.iter().enumerate() {
            col = col.child(source_block(c, i, src, false, cx));
        }
    }
    if let Some(q) = &c.question {
        col = col.child(
            div()
                .text_size(px(13.5))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink(Token::Ink))
                .child(italics(q)),
        );
    }
    for line in &c.thread {
        col = col.child(if line.mine {
            div()
                .font_family(theme::PROSE_FONT)
                .italic()
                .text_size(px(15.))
                .line_height(px(21.))
                .text_color(ink(Token::Ink))
                .child(line.body.clone())
        } else {
            div()
                .text_size(px(13.5))
                .line_height(px(20.))
                .text_color(ink(Token::Ink2))
                .child(italics(&line.body))
        });
    }
    let meta = c.meta(now);
    col = col.child(
        div()
            .font_family(theme::MONO_FONT)
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(ink(Token::Ink3))
            .child(meta),
    );
    if replying {
        col = col.child(
            div()
                .w_full()
                .rounded(px(6.))
                .border_1()
                .border_color(color::input())
                .bg(color::field())
                .px(px(8.))
                .py(px(4.))
                .font_family(theme::PROSE_FONT)
                .text_size(px(14.))
                .child(field),
        );
    }
    col = col.children(waiting);
    if let Some(line) = failed_line {
        col = col.child(
            div()
                .font_family(theme::MONO_FONT)
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(ink(Token::Ink3))
                .debug_selector(|| "card-save-failed".into())
                .child(line),
        );
    }
    let (a, d, p, rpl, k) = (
        c.id.clone(),
        c.id.clone(),
        c.id.clone(),
        c.id.clone(),
        c.id.clone(),
    );
    let act = |action: Action, id: String| {
        cx.listener(move |this, _, window, cx| {
            // The card's own click would toggle it shut under the button (QA 50 P2-2).
            cx.stop_propagation();
            let id = id.clone();
            let _ = this.ws.update(cx, |w, cx| {
                w.dismiss_soft_keyboard(window, cx);
                w.reader_act(&id, action, cx);
                w.reader_hand_back_keys(window, cx);
            });
        })
    };
    let pinned = c.state == State::Pinned;
    col = col.child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .pt(px(6.))
            .ml(px(-28.))
            .pl(px(28.))
            .w(px(margin_w() + OVER_R - 14.))
            .when(c.state == State::Uncertain, |d| {
                d.child(
                    Button::outline("note-keep-here")
                        .sized(ButtonSize::Xs)
                        .h(px(26.))
                        .label(crate::settings::tr("就放这里", "Keep here"))
                        .on_click(act(Action::KeepHere, k)),
                )
            })
            .child(
                Button::primary("note-accept")
                    .sized(ButtonSize::Xs)
                    .h(px(26.))
                    .label("Fair point")
                    .when(keys, |b| b.kbd("A"))
                    .debug_selector(|| "note-accept".into())
                    .on_click(act(Action::Accept, a)),
            )
            .child(
                Button::outline("note-dismiss")
                    .sized(ButtonSize::Xs)
                    .h(px(26.))
                    .label("Dismiss")
                    .when(keys, |b| b.kbd("D"))
                    .on_click(act(Action::Dismiss, d)),
            )
            .child(
                Button::outline("note-argue")
                    .sized(ButtonSize::Xs)
                    .h(px(26.))
                    .label("Argue back")
                    .when(keys, |b| b.kbd("R"))
                    .debug_selector(|| "note-argue".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Argue back opens the reply field; the card must stay open for it.
                        cx.stop_propagation();
                        let id = rpl.clone();
                        let _ = this
                            .ws
                            .update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
                    })),
            )
            .child(
                Button::outline("note-pin")
                    .sized(ButtonSize::Xs)
                    .h(px(26.))
                    .icon("pin-tack")
                    .aria_label("Pin")
                    .selected(pinned)
                    .on_click(act(Action::Pin, p)),
            ),
    );
    base.py(px(12.))
        .pl(px(12.))
        .pr(px(14.))
        .w(px(margin_w() + OVER_L + OVER_R))
        .rounded(px(10.))
        .bg(ink(Token::Raised))
        .border_1()
        .border_color(ink(Token::Rule2))
        .shadow(crate::design::shadow::note())
        .child(col)
}

/// Unsent words waiting in a card, in the field's own box: a half-typed reply, or a comment of
/// your own not yet sent. One face for both, so a draft looks the same wherever it waits.
fn draft_box(words: String) -> Div {
    div()
        .w_full()
        .rounded(px(6.))
        .border_1()
        .border_color(color::input())
        .bg(color::field())
        .px(px(8.))
        .py(px(4.))
        .cursor_text()
        .font_family(theme::PROSE_FONT)
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(ink(Token::Ink2))
        .child(words)
}

/// A note of the author's (mockup `.mn.k-you`): a pear swatch, "You", what it is on, then the words in
/// the author's own serif, italic. Open: when it was made, and Edit and Delete. Editing: the field.
fn own_card(
    c: &Card,
    open: bool,
    keys: bool,
    editing: bool,
    failed: bool,
    card_failed_line: Option<String>,
    on_highlight: bool,
    draft: Option<String>,
    field: Entity<crate::input::TextField>,
    now: i64,
    cx: &mut Context<MarginView>,
) -> impl IntoElement {
    let (id, id_hover) = (c.id.clone(), c.id.clone());
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(HEAD))
        .child(
            div()
                .flex_none()
                .size(px(HEAD))
                .rounded(px(6.))
                .bg(ink(Token::HlMark)),
        )
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(HEAD))
                .font_weight(FontWeight(650.))
                .text_color(ink(Token::Ink))
                .child("You"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .line_height(px(HEAD))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink(Token::Ink3))
                .child(if on_highlight {
                    "on your highlight"
                } else {
                    "on your note"
                }),
        );
    let words = |s: String| {
        div()
            .pl(px(28.))
            .font_family(theme::PROSE_FONT)
            .italic()
            .text_size(px(16.))
            .line_height(px(21.6))
            .text_color(ink(Token::Ink2))
            .child(s)
    };
    let mut col = div().flex().flex_col().gap(px(5.)).child(head);
    if editing {
        col = col
            .child(
                div()
                    .ml(px(28.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color::input())
                    .bg(color::field())
                    .px(px(8.))
                    .py(px(4.))
                    .child(field),
            )
            .child(
                div()
                    .pl(px(28.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    // A failed save replaces the hint (the same key twice
                    // would say nothing twice): one line, one instruction.
                    .when(failed, |d| d.debug_selector(|| "note-save-failed".into()))
                    .child(if failed {
                        format!(
                            "Not saved. {} to try again \u{b7} Esc cancels",
                            crate::shortcuts::keys("\u{21b5}")
                        )
                    } else {
                        format!(
                            "{} saves \u{b7} Esc cancels",
                            crate::shortcuts::keys("\u{21b5}")
                        )
                    }),
            );
    } else {
        if c.is_draft() {
            // not sent yet: its words wait in the field's own box, as an unsent reply's do; a
            // press on the card opens the field again
            col = col.children(draft.map(|w| {
                div()
                    .pl(px(28.))
                    .child(draft_box(w).debug_selector(|| "comment-draft".into()))
            }));
        } else {
            col = col.child(words(c.body.clone()));
        }
        if open {
            col = col.child(
                div()
                    .pl(px(28.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .child(format!("you \u{b7} {}", ago(now, c.at))),
            );
        }
        if let Some(line) = card_failed_line {
            col = col.child(
                div()
                    .pl(px(28.))
                    .font_family(theme::MONO_FONT)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(ink(Token::Ink3))
                    .debug_selector(|| "card-save-failed".into())
                    .child(line),
            );
        }
    }
    if open && !editing {
        let (e, d) = (c.id.clone(), c.id.clone());
        col = col.child(
            div()
                .flex()
                .gap(px(6.))
                .pt(px(6.))
                .pl(px(28.))
                .child(
                    Button::outline("own-edit")
                        .sized(ButtonSize::Xs)
                        .label("Edit")
                        .when(keys, |b| b.kbd("E"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let id = e.clone();
                            let _ = this
                                .ws
                                .update(cx, |w, cx| w.reader_edit_note(&id, window, cx));
                        })),
                )
                .child(
                    Button::outline("own-delete")
                        .when(cfg!(test), |b| b.debug_selector(|| "own-delete".into()))
                        .sized(ButtonSize::Xs)
                        .label("Delete")
                        .when(keys, |b| b.kbd("D"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let id = d.clone();
                            let _ = this.ws.update(cx, |w, cx| {
                                w.reader_delete(&id, cx);
                                w.reader_hand_back_keys(window, cx);
                            });
                        })),
                ),
        );
    }
    let base = div()
        .id(SharedString::from(format!("note-{}", c.id)))
        .cursor_default()
        // A card is not the text: no editor block menu from the margin (DESIGN.md §7).
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            let id = id_hover.clone();
            let _ = this
                .ws
                .update(cx, |w, cx| w.reader_hover_card(over.then_some(id), cx));
        }))
        // a press here must not reach the editor underneath: the caret stays where it was
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _, window, cx| {
            let _ = this
                .ws
                .update(cx, |w, cx| w.reader_press_card(&id, window, cx));
        }));
    if open {
        base.py(px(12.))
            .pl(px(14.))
            .pr(px(10.))
            .w(px(margin_w()))
            .rounded(px(10.))
            .bg(ink(Token::Raised))
            .border_1()
            .border_color(ink(Token::Rule2))
            .shadow(crate::design::shadow::note())
            .child(col)
    } else {
        base.w(px(margin_w())).child(col)
    }
}

/// The detached box's height, close enough to keep its buttons inside the
/// pane when it rests at the bottom: the head row alone when closed, and
/// per item its label, quote, words and buttons when open.
fn detached_box_h(open: bool, n: usize) -> f32 {
    if open { 60. + 92. * n as f32 } else { 44. }
}

/// Where the detached box starts: one gap under the lowest card (14 px from the top when there are none).
fn detached_top(tops: &[f32], wants: &[Want]) -> f32 {
    tops.iter()
        .zip(wants)
        .map(|(t, w)| t + w.height)
        .fold(None, |m: Option<f32>, b| Some(m.map_or(b, |m| m.max(b))))
        .map_or(14., |b| b + GAP)
}

/// The small "Detached" section at the foot of the margin: annotations whose text could not be
/// found again after an edit. Each can be deleted or re-attached to the text now selected.
/// Picking one selects it as a card is picked (the margin takes the keys,
/// R re-attaches and D deletes from the keyboard, as on the other cards).
/// The detached panel's own instruction. The Re-attach button carries it as
/// its tooltip while nothing is selected, and R (or the button) with no
/// selection flashes the sentence in the panel's ink.
const DETACHED_SELECT_WORDS: &str = "Select new words in the note to re-attach, or delete them.";

fn detached_section(
    items: &[super::state::Detached],
    open: bool,
    selected: Option<String>,
    focus: &gpui::FocusHandle,
    keys: bool,
    has_selection: bool,
    flashing: bool,
    hint_id: Option<String>,
    compact: bool,
    card_failed: Option<String>,
    (base, top): (f32, f32),
    cx: &mut Context<MarginView>,
) -> AnyElement {
    div()
        .absolute()
        .top(px(top))
        .left(px(base))
        .w(px(margin_w()))
        // a press here must not reach the editor underneath: it would move the caret and lose the selection to re-attach to
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(detached_group(
            items,
            open,
            selected,
            focus,
            keys,
            has_selection,
            flashing,
            hint_id,
            compact,
            card_failed,
            cx,
        ))
        .into_any_element()
}

/// The Detached list itself, in flow: the margin's foot box above, and the
/// phone comments sheet's last group (`touch_card`), drawings of one list.
pub(super) fn detached_group(
    items: &[super::state::Detached],
    open: bool,
    selected: Option<String>,
    focus: &gpui::FocusHandle,
    keys: bool,
    has_selection: bool,
    flashing: bool,
    hint_id: Option<String>,
    compact: bool,
    card_failed: Option<String>,
    cx: &mut Context<MarginView>,
) -> AnyElement {
    let head = div()
        .id("detached-head")
        .when(cfg!(test), |d| d.debug_selector(|| "detached-head".into()))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .cursor_pointer()
        .on_click(cx.listener(|this, _, window, cx| {
            let _ = this.ws.update(cx, |w, cx| {
                w.reader_toggle_detached(cx);
                w.reader_hand_back_keys(window, cx);
            });
        }))
        .child(icon(
            if open {
                "chevron-down"
            } else {
                "chevron-right"
            },
            14.,
            ink(Token::Ink3),
        ))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink(Token::Ink2))
                .child(format!(
                    "Detached ({})",
                    items.iter().filter(|d| !d.gone).count()
                )),
        );
    let mut sec = div()
        .id("detached")
        // tests: the Detached list is drawn (at the margin foot, in the phone sheet)
        .when(cfg!(test), |d| d.debug_selector(|| "detached-list".into()))
        .p(px(10.))
        .rounded(px(10.))
        .bg(ink(Token::Well))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(head);
    if open && items.iter().any(|d| !d.gone) {
        sec = sec.child(
            div()
                .id("detached-select-words")
                .role(Role::Label)
                .aria_label(DETACHED_SELECT_WORDS)
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(ink(if flashing { Token::Ink } else { Token::Ink3 }))
                .child("Their text is gone. Select new words in the note to re-attach, or delete them."),
        );
    }
    if open {
        for d in items {
            if d.gone {
                let deleted = cx
                    .try_global::<UndoList>()
                    .and_then(|l| l.of(&d.id))
                    .is_some_and(|g| g.deleted);
                sec = sec.child(gone_strip(&d.id, deleted, cx).px(px(6.)));
                continue;
            }
            let (r, x) = (d.all_ids(), d.all_ids());
            let s = d.id.clone();
            let picked = selected.as_deref() == Some(d.id.as_str());
            // One box in both states: the same padding and left edge picked
            // or not (the picked 1 px border eats into its padding), only
            // border, fill and shadow change, so the content never jumps
            // when the pick walks the list and the buttons never touch the
            // bottom edge.
            let mut item = div()
                .id(SharedString::from(format!("detached-{}", d.id)))
                .when(cfg!(test), |i| {
                    let id = d.id.clone();
                    i.debug_selector(move || format!("detached-item-{id}"))
                })
                .relative()
                .flex()
                .flex_col()
                .gap(px(2.))
                .pt(px(4.))
                .pb(px(6.))
                .px(px(6.))
                .cursor_pointer()
                .when(picked, |i| {
                    holds_keys(i, focus)
                        .rounded(px(6.))
                        .border_1()
                        .border_color(ink(Token::Rule2))
                        .bg(ink(Token::Raised))
                        .shadow(crate::design::shadow::note())
                        .pt(px(3.))
                        .pb(px(5.))
                        .px(px(5.))
                        .when(crate::design::focus::visible(), |i| {
                            i.child(crate::design::focus::ring(6.))
                        })
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let _ = this
                        .ws
                        .update(cx, |w, cx| w.reader_press_card(&s, window, cx));
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(ink(Token::Ink3))
                        .child(icon("pen-line", 12., ink(Token::Ink3)))
                        .child(d.label),
                )
                .child(
                    div()
                        .font_family(theme::PROSE_FONT)
                        .italic()
                        .text_size(px(14.))
                        .line_height(px(19.))
                        .text_color(ink(Token::Ink2))
                        .child(format!(
                            "\u{201c}{}\u{201d}",
                            super::own::snippet(&super::own::plain(&d.quote), 70)
                        )),
                );
            if !d.body.is_empty() {
                item = item.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink2))
                        .child(super::own::snippet(&super::own::plain(&d.body), 90)),
                );
            }
            if card_failed.as_deref() == Some(d.id.as_str()) {
                item = item.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(ink(Token::Ink3))
                        .child("Not saved."),
                );
            }
            // No selection (off phones, where the tap arms instead): the
            // button is dim, and its tooltip says the panel's sentence.
            let dim = !compact && !has_selection;
            // Item 80: after R with nothing selected, the sentence stands
            // in this entry itself, where the eye already is.
            let item = item.when(flashing && hint_id.as_deref() == Some(d.id.as_str()), |i| {
                i.child(
                    div()
                        .debug_selector(|| "detached-entry-hint".into())
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(ink(Token::Ink2))
                        .child("Select new words in the note first"),
                )
            });
            sec = sec.child(
                item.child(
                    div()
                        .flex()
                        .gap(px(3.))
                        .pt(px(3.))
                        .child(
                            div()
                                .id(SharedString::from(format!("reattach-tip-{}", d.id)))
                                .when(dim, |d| d.tip(DETACHED_SELECT_WORDS, None))
                                .child(
                                    Button::outline(SharedString::from(format!(
                                        "reattach-{}",
                                        d.id
                                    )))
                                    .sized(if crate::delu_mobile::touch_targets() {
                                        ButtonSize::Touch
                                    } else {
                                        ButtonSize::Xs
                                    })
                                    .when(cfg!(test), |b| {
                                        b.debug_selector(|| "detached-reattach".into())
                                    })
                                    .label("Re-attach to selection")
                                    .when(picked && keys, |b| b.kbd("R"))
                                    .when(dim, |b| b.disabled(true))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        let ids = r.clone();
                                        let _ = this.ws.update(cx, |w, cx| {
                                            w.reader_reattach_all(&ids, window, cx)
                                        });
                                    })),
                                ),
                        )
                        .child(
                            Button::outline(SharedString::from(format!("drop-{}", d.id)))
                                .sized(if crate::delu_mobile::touch_targets() {
                                    ButtonSize::Touch
                                } else {
                                    ButtonSize::Xs
                                })
                                .when(cfg!(test), |b| {
                                    b.debug_selector(|| "detached-delete".into())
                                })
                                .label("Delete")
                                .when(picked && keys, |b| b.kbd("D"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let ids = x.clone();
                                    let _ = this.ws.update(cx, |w, cx| {
                                        w.reader_delete_all(&ids, cx);
                                        w.reader_hand_back_keys(window, cx);
                                    });
                                })),
                        ),
                ),
            );
        }
    }
    sec.into_any_element()
}

/// An earlier note's claim in a tinted block, its title and date under it in mono (mockup .mn-quote).
/// Clicking it opens that note at the quoted block.
fn source_block(
    c: &Card,
    i: usize,
    src: &super::state::Source,
    inset: bool,
    cx: &mut Context<MarginView>,
) -> impl IntoElement {
    let (note_id, quote) = (src.note_id.clone(), src.quote.clone());
    let cite = match &src.date {
        Some(d) => format!("{} \u{b7} {d}", src.title),
        None => src.title.clone(),
    };
    div()
        .id(SharedString::from(format!("source-{}-{i}", c.id)))
        // tests: the earlier note's line carries a date
        .when(cfg!(test) && src.date.is_some(), |d| {
            d.debug_selector(|| "margin-source-dated".into())
        })
        .cursor_pointer()
        .when(inset, |d| d.ml(px(28.)))
        .mt(px(2.))
        .mb(px(4.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(6.))
        .bg(ink(Token::Well))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            let (n, q) = (note_id.clone(), quote.clone());
            let _ = this
                .ws
                .update(cx, |w, cx| w.reader_open_source(&n, &q, window, cx));
        }))
        .child(
            div()
                .font_family(theme::PROSE_FONT)
                .text_size(px(15.5))
                .line_height(px(21.))
                .text_color(ink(Token::Ink))
                .child(format!("\u{201c}{}\u{201d}", src.quote)),
        )
        .child(
            div()
                .mt(px(4.))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(theme::MONO_FONT)
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(ink(Token::Ink3))
                .child(cite),
        )
}

/// What a dismissed or deleted comment leaves for [`super::state::UNDO_SECS`]: the word and Undo.
/// The margin, the phone sheet, the in-flow card and the Detached list all draw this one line.
pub(super) fn gone_strip(id: &str, deleted: bool, cx: &mut Context<MarginView>) -> Div {
    let (press, tid) = (id.to_owned(), id.to_owned());
    div()
        .when(cfg!(test), |d| {
            d.debug_selector(move || {
                let word = if deleted { "deleted" } else { "dismissed" };
                format!("{word}-line-{tid}")
            })
        })
        // Undo is no press into the text: the caret stays where it was
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .opacity(0.55)
        .flex()
        .items_center()
        .gap(px(8.))
        .py(px(4.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(ink(Token::Ink3))
                .child(if deleted {
                    say::DELETED
                } else {
                    say::DISMISSED
                }),
        )
        .child(
            Button::link(SharedString::from(format!("note-undo-{id}")))
                .sized(if crate::delu_mobile::touch_targets() {
                    ButtonSize::Touch
                } else {
                    ButtonSize::Xs
                })
                // tests/e2e clicks it too
                .debug_selector(|| "note-undo".into())
                .label("Undo")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let id = press.clone();
                    let _ = this.ws.update(cx, |w, cx| w.reader_undo(&id, cx));
                })),
        )
}

fn fewer_prompt(
    kind: delu_annot::Kind,
    base: f32,
    cx: &mut Context<MarginView>,
) -> impl IntoElement {
    let label = kinds::style(kind).label;
    div()
        .absolute()
        .top(px(40.))
        .left(px(base + INSET))
        .w(px(margin_w() - 2. * INSET))
        .p(px(10.))
        .rounded(px(10.))
        .bg(ink(Token::Well))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(ink(Token::Ink2))
                .child(format!(
                    "You dismissed two {} notes. Fewer like this?",
                    label.to_lowercase()
                )),
        )
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(
                    Button::outline("fewer-yes")
                        .sized(ButtonSize::Sm)
                        .label("Fewer")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.ws.update(cx, |w, cx| w.reader_fewer(true, cx));
                        })),
                )
                .child(
                    Button::ghost("fewer-no")
                        .sized(ButtonSize::Sm)
                        .label("Keep as is")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let _ = this.ws.update(cx, |w, cx| w.reader_fewer(false, cx));
                        })),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{detached_top, emphasis};
    use crate::delu_reader::layout::Want;
    use gpui::{FontStyle, HighlightStyle};

    #[test]
    fn margin_text_gets_italics_and_never_a_link() {
        // F25: a URL in model text is drawn as words. The margin's one mark is italic, with no
        // underline or colour, so nothing in the card can read as a link.
        let (plain, marks) = emphasis("See https://example.com/rent and *Parking* surveys");
        assert_eq!(plain, "See https://example.com/rent and Parking surveys");
        assert_eq!(marks.len(), 1);
        let (range, style) = &marks[0];
        assert_eq!(&plain[range.clone()], "Parking");
        let only_italic: HighlightStyle = HighlightStyle {
            font_style: Some(FontStyle::Italic),
            ..Default::default()
        };
        assert_eq!(style, &only_italic);
    }

    #[test]
    fn the_detached_box_sits_under_the_lowest_card() {
        let w = |top, height| Want { top, height };
        assert_eq!(detached_top(&[], &[]), 14.);
        assert_eq!(
            detached_top(&[0., 200.], &[w(0., 70.), w(200., 190.)]),
            409.
        );
        // the lowest card is the one with the lowest bottom, not the last in the list
        assert_eq!(detached_top(&[0., 50.], &[w(0., 300.), w(50., 40.)]), 319.);
    }

    /// D3: one read drifts at most three notes, 80 ms apart; a later read gets its own three.
    /// Gentle and Off never drift.
    #[test]
    fn each_read_drifts_at_most_three_notes_eighty_ms_apart() {
        use super::{READ_MS, drift_delays};
        use crate::design::motion::{DRIFT_GAP, DRIFT_MAX};
        let read = |prefix: &str, n: usize, at: i64| -> Vec<(String, i64)> {
            (0..n)
                .map(|i| (format!("{prefix}{i}"), at + i as i64))
                .collect()
        };
        let one = read("a", 5, 1_000);
        let out = drift_delays(&one, true);
        assert_eq!(out.len(), DRIFT_MAX);
        for i in 0..DRIFT_MAX {
            assert_eq!(
                out[&format!("a{i}")],
                DRIFT_GAP * i as u32,
                "note {i} leaves {i} gaps after the first"
            );
        }
        assert!(!out.contains_key("a3") && !out.contains_key("a4"));
        // a read more than READ_MS after the first has its own three
        let mut two = one;
        two.extend(read("b", 4, 1_000 + READ_MS + 1));
        let out = drift_delays(&two, true);
        assert_eq!(out.len(), 2 * DRIFT_MAX);
        assert_eq!(out["b0"], std::time::Duration::ZERO);
        // Gentle and Off: no drift, the note is simply there
        assert!(drift_delays(&two, false).is_empty());
    }

    /// D3: the curve starts at its anchor and ends exactly in the slot, and the trail bows out of
    /// the straight line as it travels.
    #[test]
    fn a_drifting_note_lands_exactly_in_its_slot() {
        use super::drift_point;
        use gpui::{point, px};
        let start = point(px(-48.), px(30.));
        let control = point(px(-24.), px(1.));
        assert_eq!(drift_point(start, control, 0.), (-48., 30.));
        assert_eq!(drift_point(start, control, 1.), (0., 0.));
        let mid = drift_point(start, control, 0.5);
        assert!(mid.0 > -48. && mid.0 < 0., "{mid:?}");
        assert!(
            mid.1 < 15.,
            "the trail bows above the straight line: {mid:?}"
        );
    }

    /// D3: the start is never over the text column and never further than DRIFT_REACH; the
    /// sentence's line is where it leaves from.
    #[test]
    fn the_drift_leaves_from_the_sentence_not_over_the_prose() {
        use super::drift_arc;
        use crate::delu_reader::state::COLUMN_GAP;
        use crate::design::motion::DRIFT_REACH;
        use gpui::{Bounds, point, px, size};
        let block = Bounds::new(point(px(0.), px(400.)), size(px(620.), px(20.)));
        let (start, control) = drift_arc(50., Some(&block), 100., 5.);
        assert!(
            f32::from(start.x) <= -(COLUMN_GAP - 4.) + 0.01,
            "left edge stays in the gap: {start:?}"
        );
        assert!(f32::from(start.x) >= -DRIFT_REACH, "{start:?}");
        // 400 - 100 + 5 - 10 - 50 = 245, clamped to 60
        assert_eq!(f32::from(start.y), DRIFT_REACH);
        assert!(f32::from(control.y) < f32::from(start.y), "{control:?}");
    }
}
