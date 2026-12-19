//! The writing surface's small effects, from docs/plans/gpu-ui-ideas.html:
//! W2 "A caret that lands", W5 "The typographer's blink", and the frame maths
//! for W3 "Paragraph fog" (drawn by the list's items).
//!
//! Each is one shot, triggered by what the writer did, and it schedules frames
//! only while it runs: a glide is [`motion::CARET_GLIDE`] after a jump, a hint
//! [`motion::HINT`] after a 400 ms pause, and the fog fades once over
//! [`motion::FOG_FADE`] when the paragraph changes. Nothing is left running at
//! rest. The motion level decides what plays: Playful gets the travel and the
//! fade, Gentle the instant state, and Off (or the OS's reduced motion) none.

use super::text::SharedLayoutCache;
use super::view::Editor;
use crate::design::motion;
use crate::editor_theme::Theme;
use crate::model::BlockId;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    SharedString, Styled, Task, Window, div, point, px,
};
use std::time::Duration;
use web_time::Instant;

/// W2's travel: the caret lands on `ease_out` over [`motion::CARET_GLIDE`].
#[derive(Clone, Copy, Debug)]
pub(super) struct CaretGlide {
    pub from: Point<Pixels>,
    pub to: Point<Pixels>,
    pub start: Instant,
    pub line_height: Pixels,
}

/// Where a gliding caret is `elapsed` after the jump, and whether it moves yet.
/// Pure, so the start, middle and end are tests.
pub(super) fn caret_glide_at(
    from: Point<Pixels>,
    to: Point<Pixels>,
    elapsed: Duration,
) -> (Point<Pixels>, bool) {
    let t = (elapsed.as_secs_f32() / motion::CARET_GLIDE.as_secs_f32()).min(1.);
    let k = motion::ease_out(t);
    (
        point(from.x + (to.x - from.x) * k, from.y + (to.y - from.y) * k),
        t < 1.,
    )
}

/// Whether a caret move is a jump worth travelling: Playful only, never while
/// reading, and more than about one line (a click inside the same paragraph
/// still lands at once).
pub(super) fn wants_glide(
    from: Point<Pixels>,
    to: Point<Pixels>,
    line_height: Pixels,
    playful: bool,
    read_only: bool,
) -> bool {
    playful && !read_only && (to.y - from.y).abs() > line_height * 1.25
}

/// A trail caret `k` steps behind the head (the mockup's three ghosts): the
/// point, and its alpha.
pub(super) fn caret_trail(
    from: Point<Pixels>,
    head: Point<Pixels>,
    k: usize,
) -> (Point<Pixels>, f32) {
    let back = k as f32 * 0.06;
    (
        point(
            head.x + (from.x - head.x) * back,
            head.y + (from.y - head.y) * back,
        ),
        (1. - k as f32 * 0.28) * 0.5,
    )
}

/// W3's fog over one row: `fogged` now and `was` before the paragraph changed,
/// `elapsed` into the crossfade (None: it has settled). Gentle and Off have no
/// fade; Off has no fog at all, which the caller decides before asking.
pub(super) fn fog_alpha(fogged: bool, was: bool, elapsed: Option<Duration>, playful: bool) -> f32 {
    let at = |f: bool| if f { motion::FOG_ALPHA } else { 0. };
    match (playful, elapsed) {
        (true, Some(e)) => {
            let k = (e.as_secs_f32() / motion::FOG_FADE.as_secs_f32()).min(1.);
            at(was) + (at(fogged) - at(was)) * motion::ease_out(k)
        }
        _ => at(fogged),
    }
}

/// W5's hint: the glyph that replaced what was typed, where it sits, and when
/// it was allowed to show.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hint {
    pub kind: super::core::Typographic,
    pub block: BlockId,
    /// The caret's offset after the substituted glyph: where the hint points.
    pub offset: usize,
    pub start: Instant,
    /// The glyph's window point and line, refreshed each frame from the layout
    /// that the list is about to replace (`poll_caret_effects`).
    pub at: Point<Pixels>,
    pub line_height: Pixels,
    pub laid_out: bool,
}

/// The pause after a substitution before its hint may show, and the typing
/// generation it belongs to (any later key cancels it).
#[derive(Clone, Copy, Debug)]
pub(super) struct HintDue {
    pub kind: super::core::Typographic,
    pub block: BlockId,
    pub offset: usize,
    pub seq: u64,
}

/// The hint's opacity `elapsed` after it shows: None once it is over. Playful
/// fades in and out; Gentle swaps in and out at full ink; Off has no hint.
pub(super) fn hint_opacity(elapsed: Duration, playful: bool) -> Option<f32> {
    if elapsed >= motion::HINT {
        return None;
    }
    if !playful {
        return Some(1.);
    }
    let e = elapsed.as_secs_f32();
    let total = motion::HINT.as_secs_f32();
    let fade_in = motion::MICRO.as_secs_f32();
    let fade_out = total - motion::EXIT.as_secs_f32();
    let a = if e < fade_in {
        e / fade_in
    } else if e > fade_out {
        (total - e) / motion::EXIT.as_secs_f32()
    } else {
        1.
    };
    Some(a.clamp(0., 1.))
}

/// What the hint says: the mono label the mockup draws (— em dash).
pub(super) fn hint_label(kind: super::core::Typographic) -> &'static str {
    use super::core::Typographic::*;
    match kind {
        EmDash => "em dash",
        Ellipsis => "\u{2026} ellipsis",
        OpenDoubleQuote => "\u{201c} open quote",
        CloseDoubleQuote => "\u{201d} close quote",
        OpenSingleQuote => "\u{2018} open quote",
        Apostrophe => "\u{2019} apostrophe",
        _ => "smart punctuation",
    }
}

/// The editor's effect state. One field on `Editor`, so the layout code only
/// calls into this module.
#[derive(Default)]
pub(super) struct Effects {
    glide: Option<CaretGlide>,
    /// A click, palette or margin jump asked to animate the next caret move.
    jump: bool,
    /// The caret's last drawn point, and when it went, waiting for the target's
    /// layout (a block scrolled into view lays out a frame later).
    from: Option<(Point<Pixels>, Instant)>,
    /// The caret the last frame drew.
    last: Option<(BlockId, usize)>,
    hint: Option<Hint>,
    due: Option<HintDue>,
    task: Option<Task<()>>,
    last_hint: Option<Instant>,
    /// Bumped by every typed key; a pending hint from an earlier key is stale.
    seq: u64,
}

impl Effects {
    /// A pointer or named jump (palette, margin note, outline) may glide.
    pub(super) fn arm_jump(&mut self) {
        self.jump = true;
    }

    /// A key is about to change the text: an earlier hint is no longer current,
    /// and a caret already travelling stops where it is (a typed key never
    /// animates the caret).
    pub(super) fn typed(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        self.glide = None;
        self.jump = false;
        self.from = None;
        self.hint = None;
        self.due = None;
        self.task = None;
    }

    /// A new note: nothing from the old one glides or points anywhere.
    pub(super) fn reset(&mut self) {
        self.glide = None;
        self.jump = false;
        self.from = None;
        self.last = None;
        self.hint = None;
        self.due = None;
        self.task = None;
    }

    /// The caret is hidden for the moment of a jump or a glide.
    pub(super) fn hides_caret(&self) -> bool {
        self.glide.is_some() || self.from.is_some()
    }
}

impl Editor {
    /// Before this frame's layout replaces last frame's: start or land a glide.
    pub(super) fn poll_caret_effects(&mut self, cache: &SharedLayoutCache, window: &mut Window) {
        let head = self.core.sel.head;
        let at = (head.block, head.offset);
        let jumped = std::mem::take(&mut self.fx.jump);
        // A move nobody asked to animate (a key, a selection step) stops a glide.
        if self.fx.last != Some(at) && !jumped {
            self.fx.glide = None;
            self.fx.from = None;
        }
        // Gentle and Off jump; only Playful travels, and never while typing.
        if jumped && motion::playful() && !self.read_only {
            // Where the caret was drawn, from the layout still in the cache.
            if let Some(from) = self
                .fx
                .last
                .and_then(|(b, o)| cache.borrow().get(&b).map(|l| l.position_for(o)))
                && self.fx.last != Some(at)
            {
                self.fx.from = Some((from, crate::clock::now()));
            }
        }
        if let Some((from, since)) = self.fx.from {
            // A block that has to scroll in lays out in this frame; give it one
            // frame, then let the caret be.
            if crate::clock::since(since) > Duration::from_millis(80) {
                self.fx.from = None;
            } else if let Some(layout) = cache.borrow().get(&head.block) {
                let to = layout.position_for(head.offset);
                let lh = layout.line_height;
                self.fx.from = None;
                if wants_glide(from, to, lh, motion::playful(), self.read_only) {
                    self.fx.glide = Some(CaretGlide {
                        from,
                        to,
                        start: motion::now(),
                        line_height: lh,
                    });
                    self.caret_sink.borrow_mut().visible = true;
                }
            }
        }
        if let Some(glide) = &self.fx.glide {
            if motion::since(glide.start) >= motion::CARET_GLIDE {
                self.fx.glide = None;
            } else {
                window.request_animation_frame();
            }
        }
        // W5's hint points at the glyph's place in the layout about to be replaced.
        if let Some(hint) = &mut self.fx.hint {
            match cache.borrow().get(&hint.block) {
                Some(layout) => {
                    hint.at = layout.position_for(hint.offset);
                    hint.line_height = layout.line_height;
                    hint.laid_out = true;
                }
                None => hint.laid_out = false,
            }
        }
        self.fx.last = Some(at);
    }

    /// The gliding caret over the page (head and its three trail ghosts).
    pub(super) fn caret_glide_el(&self) -> Option<AnyElement> {
        let glide = self.fx.glide?;
        let (head, moving) = caret_glide_at(glide.from, glide.to, motion::since(glide.start));
        if !moving {
            return None;
        }
        let origin = self.content_origin.get();
        let font_h = glide.line_height * 0.74;
        let top = |p: Point<Pixels>| p.y + (glide.line_height - font_h) / 2. - origin.y;
        let mut layer = div().absolute().inset_0();
        for k in (1..=3).rev() {
            let (p, a) = caret_trail(glide.from, head, k);
            layer = layer.child(
                div()
                    .absolute()
                    .left(p.x - origin.x)
                    .top(top(p))
                    .w(px(2.))
                    .h(font_h)
                    .rounded(px(1.))
                    .bg(Theme::caret().opacity(a)),
            );
        }
        Some(
            layer
                .child(
                    div()
                        .absolute()
                        .left(head.x - origin.x)
                        .top(top(head))
                        .w(px(2.))
                        .h(font_h)
                        .rounded(px(1.))
                        .bg(Theme::caret())
                        .debug_selector(|| "caret-glide".into()),
                )
                .into_any_element(),
        )
    }

    /// After a substitution: show its hint once the writer pauses. Never in the
    /// middle of a word, never more than one hint in ten seconds, and silent
    /// when the motion level is Off.
    pub(super) fn note_typographic(
        &mut self,
        kind: super::core::Typographic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !motion::animating() {
            return;
        }
        let now = crate::clock::now();
        if self
            .fx
            .last_hint
            .is_some_and(|t| now.duration_since(t) < motion::HINT_GAP)
        {
            return;
        }
        let head = self.core.sel.head;
        if self.mid_word(head.block, head.offset) {
            return;
        }
        let seq = self.fx.seq;
        self.fx.due = Some(HintDue {
            kind,
            block: head.block,
            offset: head.offset,
            seq,
        });
        self.fx.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(motion::HINT_DELAY).await;
            let _ = this.update_in(cx, |e, window, cx| e.show_hint(seq, window, cx));
        }));
    }

    /// The pause after a substitution is over: show the hint if the writer is
    /// still there, still at the glyph, and still not mid-word.
    fn show_hint(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(due) = self.fx.due.take() else {
            return;
        };
        if !motion::animating() {
            return;
        }
        if seq != self.fx.seq || due.seq != seq || !self.focus.is_focused(window) {
            return;
        }
        let head = self.core.sel.head;
        if head.block != due.block || head.offset != due.offset {
            return;
        }
        if self.mid_word(due.block, due.offset) {
            return;
        }
        let now = crate::clock::now();
        if self
            .fx
            .last_hint
            .is_some_and(|t| now.duration_since(t) < motion::HINT_GAP)
        {
            return;
        }
        self.fx.last_hint = Some(now);
        self.fx.hint = Some(Hint {
            kind: due.kind,
            block: due.block,
            offset: due.offset,
            start: motion::now(),
            at: Point::default(),
            line_height: px(20.),
            laid_out: false,
        });
        if !motion::playful() {
            // Gentle swaps the hint in and out: one wake-up takes it away, no frames.
            // (Playful's fade asks for its frames from the hint's own render.)
            self.fx.task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(motion::HINT).await;
                let _ = this.update(cx, |e, cx| {
                    if e.fx.hint.take().is_some() {
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    /// Test probe: whether a hint is waiting, on screen, and its block laid out.
    #[cfg(test)]
    pub(crate) fn typography_probe(&self) -> (bool, bool, u64, bool, bool, u128) {
        (
            self.fx.due.is_some(),
            self.fx.hint.is_some(),
            self.fx.seq,
            self.fx.last_hint.is_some(),
            self.fx
                .hint
                .is_some_and(|h| self.cache.borrow().contains_key(&h.block)),
            self.fx
                .hint
                .map_or(0, |h| motion::since(h.start).as_millis()),
        )
    }

    /// The substituted glyph is between words (or at an edge), not inside one.
    fn mid_word(&self, block: BlockId, offset: usize) -> bool {
        let Some(t) = self.core.text_of(block) else {
            return true;
        };
        let before = t.text[..offset].chars().next_back();
        let after = t.text[offset..].chars().next();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        before.is_some_and(word) || after.is_some_and(word)
    }

    /// The typographer's mono hint below the caret, fading over its 700 ms.
    pub(super) fn typography_hint_el(&mut self, window: &mut Window) -> Option<AnyElement> {
        let hint = self.fx.hint?;
        if !motion::animating() {
            // Off takes the hint at once, even if it was showing at Gentle.
            self.fx.hint = None;
            return None;
        }
        let alpha = match hint_opacity(motion::since(hint.start), motion::playful()) {
            Some(a) => a,
            None => {
                self.fx.hint = None;
                return None;
            }
        };
        if motion::playful() {
            // The fade: frames until it is gone. Gentle has its one wake-up timer.
            window.request_animation_frame();
        }
        if !hint.laid_out {
            return None;
        }
        let (caret, line_height) = (hint.at, hint.line_height);
        let origin = self.content_origin.get();
        let label = hint_label(hint.kind);
        let width = px(label.chars().count() as f32 * 5.4 + 14.);
        let view = self.page.viewport_bounds();
        let mut left = caret.x - px(4.);
        if left + width > view.right() - px(8.) {
            left = (view.right() - px(8.) - width).max(view.left() + px(8.));
        }
        let below = caret.y + line_height - px(2.);
        let top = if below + px(22.) > view.bottom() - px(6.) {
            caret.y - px(24.)
        } else {
            below
        };
        Some(
            div()
                .absolute()
                .left(left - origin.x)
                .top(top - origin.y)
                .h(px(20.))
                .w(width)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_1()
                .border_color(crate::delu_theme::color(crate::delu_theme::Token::Rule2))
                .bg(crate::delu_theme::color(crate::delu_theme::Token::Raised))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(9.))
                .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink2))
                .opacity(alpha)
                .debug_selector(|| "typography-hint".into())
                .child(SharedString::from(label))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W2: the caret starts where it was, passes between the two lines, and
    /// lands exactly, with no frame after.
    #[test]
    fn a_caret_glides_and_lands() {
        let from = point(px(10.), px(20.));
        let to = point(px(40.), px(220.));
        let (start, moving) = caret_glide_at(from, to, Duration::ZERO);
        assert_eq!(start, from);
        assert!(moving);
        let (mid, moving) = caret_glide_at(from, to, motion::CARET_GLIDE / 2);
        assert!(moving);
        assert!(mid.x > from.x && mid.x < to.x);
        assert!(mid.y > from.y && mid.y < to.y);
        // `ease_out` is ahead of the halfway point in time.
        assert!(mid.y > px(120.));
        let (end, moving) = caret_glide_at(from, to, motion::CARET_GLIDE);
        assert!(!moving);
        assert_eq!((end.x, end.y), (to.x, to.y));
    }

    /// W2: one line (or less) is no jump; Gentle, Off and reading never travel.
    #[test]
    fn only_a_playful_jump_glides() {
        let a = point(px(10.), px(20.));
        let one = point(px(10.), px(40.));
        let three = point(px(10.), px(90.));
        assert!(!wants_glide(a, one, px(20.), true, false));
        assert!(wants_glide(a, three, px(20.), true, false));
        assert!(!wants_glide(a, three, px(20.), false, false));
        assert!(!wants_glide(a, three, px(20.), true, true));
    }

    /// W3: Playful eases from the old fog to the new; Gentle jumps to the new
    /// state; a row that is focused at both ends never fogs.
    #[test]
    fn the_fog_crossfades_once() {
        let alpha = motion::FOG_ALPHA;
        // Start: a row that was fogged and is being focused is still fogged.
        assert_eq!(fog_alpha(false, true, Some(Duration::ZERO), true), alpha);
        // Middle: part of the way to clear.
        let mid = fog_alpha(false, true, Some(motion::FOG_FADE / 2), true);
        assert!(mid > 0. && mid < alpha);
        // End: clear.
        assert_eq!(fog_alpha(false, true, Some(motion::FOG_FADE), true), 0.);
        // A row that gains the fog runs the other way.
        assert_eq!(fog_alpha(true, false, Some(Duration::ZERO), true), 0.);
        assert_eq!(fog_alpha(true, false, Some(motion::FOG_FADE), true), alpha);
        // Gentle has no fade at all.
        assert_eq!(fog_alpha(true, false, Some(Duration::ZERO), false), alpha);
        // The caret's paragraph stays full ink.
        assert_eq!(fog_alpha(false, false, None, false), 0.);
    }

    /// W5: Playful fades in, holds and fades out; Gentle is full ink at once and
    /// gone at the same deadline; Off has nothing.
    #[test]
    fn the_hint_fades_then_is_gone() {
        assert_eq!(hint_opacity(Duration::ZERO, true), Some(0.));
        let mid = hint_opacity(motion::HINT / 2, true).unwrap();
        assert!(mid > 0.99);
        let out = hint_opacity(motion::HINT - motion::EXIT / 2, true).unwrap();
        assert!(out > 0. && out < 1.);
        assert_eq!(hint_opacity(motion::HINT, true), None);
        assert_eq!(hint_opacity(Duration::ZERO, false), Some(1.));
        assert_eq!(
            hint_opacity(motion::HINT - Duration::from_millis(1), false),
            Some(1.)
        );
        assert_eq!(hint_opacity(motion::HINT, false), None);
    }
}
