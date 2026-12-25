//! The page opening out of the folder page's cards, and going back into them. A note's card is its
//! sheet: it goes from its place there to its place here, its title with it word by word, and the
//! words that were on it give way to the page's own. A note without a card there comes out of its
//! folder's card, or from behind the held note.
//!
//! Each sheet has one number that says how far it is, so the way turns round at any moment.
//! Frames are asked for only while something moves.

use std::ops::Range;

use gpui::*;
use web_time::Instant;

use super::super::atoms::c;
use super::curve::P;
use super::plan::Rect;
use super::view::{boxes, tall};
use crate::delu_theme::Token;
use crate::sidebar_drag::Fade;
use crate::store::EntryKey;

/// What is on screen waits this long for what never comes, in seconds.
pub(super) const WAIT: f32 = 0.6;
/// One sheet starts this much after the one before it.
const STEP: f32 = 0.014;
const STEPS: usize = 9;
/// A sheet this far is where the hand expects it: the page answers from here.
const THERE: f32 = 0.93;
/// Where a plain fade is used, how long it takes.
pub(super) const PLAIN: f32 = 0.16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The page has not been read: the folder page is still what shows.
    Waiting,
    Opening,
    Open,
    Closing,
    /// Every card is in its place: the folder page may come.
    Left,
}

/// A card of the folder page as it is drawn there now.
pub(super) struct Found {
    pub(super) bounds: Bounds<Pixels>,
    /// The note's own card, with the place of its title: left, top and width. None: its folder's.
    pub(super) title: Option<[f32; 3]>,
}

/// Where a sheet comes from.
#[derive(Debug, Clone, Default)]
pub(super) struct Card {
    pub(super) rect: Rect,
    /// The note's own card: the title and the first words are on it.
    pub(super) own: bool,
    /// It came when the page was there already: it comes from behind the held note, where that is.
    pub(super) late: bool,
    /// The room at the left of its words.
    pub(super) pad: f32,
    /// Where its text begins, under the title.
    pub(super) text: f32,
    /// Each word of the title: its left, and the middle of its line. None for one that is cut off.
    words: Vec<Option<P>>,
}

pub(super) struct Grow {
    phase: Phase,
    /// With less motion the page fades in and out, and nothing travels.
    plain: bool,
    age: f32,
    last: Option<Instant>,
    /// The held note, each other note, and the list: 0 is its card, 1 its place on the page.
    ways: Vec<Fade>,
    /// How far the folder page is gone.
    gone: Fade,
    /// How much of the lines is drawn.
    lines: f32,
    /// In the order of `ways`.
    cards: Vec<Card>,
    /// The row of each note on the folder page, the held note's first.
    pub(super) rows: Vec<Option<EntryKey>>,
    /// The page has been read since the last [`Grow::fit`].
    pub(super) read: bool,
    /// Where the held note was last, in the window, but for its way to and from its card.
    place: Rect,
    /// Read again, the page has the held note elsewhere: where it was, and how far it is from there.
    moved: Option<(Rect, Fade)>,
}

/// One frame of the way.
pub(super) struct Flight {
    ways: Vec<f32>,
    cards: Vec<Card>,
    /// The sheets are about where they belong: the page can be used.
    pub(super) ready: bool,
    pub(super) lines: f32,
    /// Only the words: the Graph draws the sheets.
    pub(super) bare: bool,
}

/// One sheet in that frame.
#[derive(Clone, Copy)]
pub(super) struct Leg<'a> {
    pub(super) u: f32,
    /// How far the page's own text is there.
    pub(super) text: f32,
    pub(super) card: &'a Card,
    pub(super) bare: bool,
}

fn toward(from: &Fade, to: f32, k: f32, c: f32) -> Fade {
    let mut way = Fade::new(from.p, k, c);
    way.v = from.v;
    way.to = to;
    way
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn between(a: Rect, b: Rect, t: f32) -> Rect {
    Rect {
        x: lerp(a.x, b.x, t),
        y: lerp(a.y, b.y, t),
        w: lerp(a.w, b.w, t),
        h: lerp(a.h, b.h, t),
    }
}

/// Where a note waits that has no card of its own: behind the held one.
fn behind(held: Rect) -> Rect {
    Rect {
        x: held.x + 4.,
        y: held.y + 4.,
        w: (held.w - 8.).max(1.),
        h: (held.h - 8.).max(1.),
    }
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Grow {
    pub(super) fn new(plain: bool) -> Self {
        Self {
            phase: Phase::Waiting,
            plain,
            age: 0.,
            last: None,
            ways: Vec::new(),
            gone: Fade::new(0., 256., 32.),
            lines: 0.,
            cards: Vec::new(),
            rows: Vec::new(),
            read: false,
            place: Rect::default(),
            moved: None,
        }
    }

    /// For a page that is there already, about to go back into the cards.
    pub(super) fn open(plain: bool) -> Self {
        let there = Fade::new(1., 256., 32.);
        Self {
            phase: Phase::Open,
            ways: vec![there],
            gone: there,
            lines: 1.,
            cards: vec![Card::default()],
            rows: vec![None],
            read: true,
            ..Self::new(plain)
        }
    }

    /// The page has not been read yet: whether to go on showing the folder page.
    pub(super) fn waits(&mut self, now: Instant) -> bool {
        self.tick(now);
        self.phase == Phase::Waiting && self.age < WAIT
    }

    /// The page has been read, for the first time or again. A note that was on it already goes on
    /// from where it is; a new one is as far as the held note. Where the page is there already, or
    /// the held note was alone on it, the new ones come from behind the held note.
    pub(super) fn fit(&mut self, rows: Vec<Option<EntryKey>>) {
        self.read = false;
        let first = self.phase == Phase::Waiting;
        let alone = self.phase == Phase::Opening && self.rows.len() == 1;
        let late = !self.plain && (alone || self.phase == Phase::Open);
        let start = Fade::new(if self.plain { 1. } else { 0. }, 132., 23.);
        let held = self.ways.first().copied().unwrap_or(start);
        let was = |row: Option<&EntryKey>| {
            let i = self
                .rows
                .iter()
                .position(|r| row.is_some() && r.as_ref() == row)?;
            Some((*self.ways.get(i)?, self.cards.get(i)?.clone()))
        };
        let behind = || {
            let card = Card {
                late: true,
                ..Card::default()
            };
            (start, card)
        };
        let list = if late && self.rows.len() == 1 {
            behind()
        } else {
            let way = self.ways.last().copied().unwrap_or(start);
            (way, Card::default())
        };
        let mut new = false;
        let (mut ways, mut cards): (Vec<_>, Vec<_>) = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                was(r.as_ref()).unwrap_or_else(|| {
                    if late && i > 0 {
                        new = true;
                        behind()
                    } else {
                        (held, Card::default())
                    }
                })
            })
            .unzip();
        ways.push(list.0);
        cards.push(list.1);
        if new {
            if self.rows.len() == 1 {
                self.lines = 0.;
            }
            self.moved = Some((self.place, toward(&Fade::new(0., 132., 23.), 1., 132., 23.)));
            self.phase = Phase::Opening;
            self.age = 0.;
        }
        (self.ways, self.cards, self.rows) = (ways, cards, rows);
        if first {
            self.phase = Phase::Opening;
            self.age = 0.;
        }
    }

    fn tick(&mut self, now: Instant) -> f32 {
        let dt = self.last.replace(now).map_or(0., |l| {
            now.saturating_duration_since(l).as_secs_f32().min(0.05)
        });
        self.age += dt;
        dt
    }

    /// One frame on. True while there is more to come.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        if !self.moving() {
            self.last = None;
            return false;
        }
        let dt = self.tick(now);
        let open = self.phase == Phase::Opening;
        if self.plain {
            let by = dt / PLAIN;
            self.gone.p = (self.gone.p + if open { by } else { -by }).clamp(0., 1.);
            self.lines = 1.;
            if open && self.gone.p >= 1. {
                self.phase = Phase::Open;
            } else if !open && self.gone.p <= 0. {
                self.phase = Phase::Left;
            }
            return self.moving();
        }
        let mut busy = self.moved.as_mut().is_some_and(|(_, way)| way.step(dt));
        if !busy {
            self.moved = None;
        }
        if open {
            for (i, way) in self.ways.iter_mut().enumerate() {
                if way.to < 1. && self.age >= STEP * i.min(STEPS) as f32 {
                    // off at once: the hand has waited already
                    let v = if way.p < 0.4 { way.v.max(4.6) } else { way.v };
                    *way = toward(way, 1., 132., 23.);
                    way.v = v;
                }
                busy |= way.step(dt) || way.to < 1.;
            }
            if self.gone.to < 1. {
                self.gone = toward(&self.gone, 1., 256., 32.);
            }
            if self.ways.iter().all(|w| w.p > 0.9) {
                self.lines = (self.lines + dt / 0.36).min(1.);
            }
            busy |= self.gone.step(dt) || self.lines < 1.;
            if !busy {
                self.phase = Phase::Open;
            }
        } else {
            // the lines let go first
            self.lines = (self.lines - dt / 0.08).max(0.);
            if self.lines > 0.12 {
                return true;
            }
            for way in &mut self.ways {
                if way.to > 0. {
                    *way = toward(way, 0., 225., 30.);
                }
                busy |= way.step(dt);
            }
            if self.gone.to > 0. {
                self.gone = toward(&self.gone, 0., 169., 26.);
            }
            busy |= self.gone.step(dt);
            if !busy {
                self.phase = Phase::Left;
            }
        }
        true
    }

    /// Something still moves.
    pub(super) fn moving(&self) -> bool {
        matches!(self.phase, Phase::Opening | Phase::Closing)
    }

    /// Everything is back on the folder page.
    pub(super) fn left(&self) -> bool {
        self.phase == Phase::Left
    }

    /// Turns to go back. False when it is on its way already, or has not begun.
    pub(super) fn shut(&mut self) -> bool {
        let goes = matches!(self.phase, Phase::Opening | Phase::Open);
        if goes {
            // what has come out goes to its own card; what is still behind the held note goes with it
            for (card, way) in self.cards.iter_mut().zip(&self.ways) {
                card.late &= way.p < 0.98;
            }
            self.phase = Phase::Closing;
            self.last = None;
        }
        goes
    }

    /// On its way back: what is read now is not shown any more.
    pub(super) fn goes_back(&self) -> bool {
        matches!(self.phase, Phase::Closing | Phase::Left)
    }

    /// Where the held note is just now when it belongs at `to`. `at` is the stage's top left.
    pub(super) fn held(&mut self, to: Rect, at: Point<Pixels>) -> Rect {
        let [x, y] = [at.x, at.y].map(f32::from);
        let now = self.moved.as_ref().map_or(to, |(from, way)| {
            let from = Rect {
                x: from.x - x,
                y: from.y - y,
                ..*from
            };
            between(from, to, way.unit())
        });
        self.place = Rect {
            x: now.x + x,
            y: now.y + y,
            ..now
        };
        now
    }

    /// How much of the folder page is seen; none once the page alone is there.
    pub(super) fn under(&self) -> Option<f32> {
        (self.phase != Phase::Open).then(|| 1. - self.gone.unit())
    }

    /// How much of the page is seen, apart from its sheets.
    pub(super) fn seen(&self) -> f32 {
        self.gone.unit()
    }

    pub(super) fn plain(&self) -> bool {
        self.plain
    }

    /// Whether the card of `row` is a sheet now: its place on the folder page is empty.
    pub(super) fn took(&self, row: &EntryKey) -> bool {
        !self.plain
            && matches!(self.phase, Phase::Opening | Phase::Closing | Phase::Left)
            && (self.rows.iter().zip(&self.cards)).any(|(r, c)| !c.late && r.as_ref() == Some(row))
    }

    /// Where each sheet comes from, as the folder page is drawn now. `at` is the stage's top left.
    pub(super) fn find(
        &mut self,
        found: &[Option<Found>],
        titles: &[&str],
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for i in 0..self.cards.len() {
            if self.cards[i].late {
                continue;
            }
            let Some(f) = found.get(i).and_then(Option::as_ref) else {
                if i == 0 && self.cards[0].rect.w == 0. {
                    // its card is not in sight there: there is nothing to go back into
                    self.plain = true;
                    return;
                }
                // the held note keeps the place it had; another comes from behind it
                if i > 0 {
                    self.cards[i] = Card {
                        rect: behind(self.cards[0].rect),
                        ..Card::default()
                    };
                }
                continue;
            };
            let from = f.bounds.origin - at;
            let rect = Rect {
                x: from.x.into(),
                y: from.y.into(),
                w: f.bounds.size.width.into(),
                h: f.bounds.size.height.into(),
            };
            let card = &mut self.cards[i];
            let kept = card.own && card.rect.w == rect.w;
            card.rect = rect;
            card.own = f.title.is_some();
            if let (Some([x, y, w]), false, Some(title)) = (f.title, kept, titles.get(i)) {
                let (words, deep) = card_title(title, w, window, cx);
                card.words = words
                    .into_iter()
                    .map(|w| w.map(|[a, b]| [a + x, b + y]))
                    .collect();
                card.pad = crate::folder_page::card_air(rect.w).0;
                card.text = y + deep;
            }
        }
    }

    pub(super) fn flight(&self) -> Option<Flight> {
        let flies =
            !self.plain && matches!(self.phase, Phase::Opening | Phase::Closing | Phase::Left);
        flies.then(|| Flight {
            ways: self.ways.iter().map(Fade::unit).collect(),
            cards: self.cards.clone(),
            ready: self.phase == Phase::Opening && self.ways.iter().all(|w| w.p > THERE),
            lines: self.lines,
            bare: false,
        })
    }
}

impl Flight {
    /// The words of `n` sheets, on their way to the Graph.
    pub(super) fn bare(n: usize) -> Self {
        Self {
            ways: vec![1.; n],
            cards: vec![Card::default(); n],
            ready: false,
            lines: 1.,
            bare: true,
        }
    }

    pub(super) fn leg(&self, i: usize) -> Option<Leg<'_>> {
        let (u, card) = (*self.ways.get(i)?, self.cards.get(i)?);
        Some(Leg {
            u,
            text: smooth((u - 0.2) / 0.4),
            card,
            bare: self.bare,
        })
    }

    /// Where sheet `i` is on its way to `to`.
    pub(super) fn at(&self, i: usize, to: Rect) -> Rect {
        self.leg(i).map_or(to, |l| between(l.card.rect, to, l.u))
    }

    /// The same for a note beside the held one, which is at `held` now.
    pub(super) fn beside(&self, i: usize, to: Rect, held: Rect) -> Rect {
        match self.leg(i).filter(|l| l.card.late) {
            Some(l) => between(behind(held), to, l.u),
            None => self.at(i, to),
        }
    }

    /// On a phone a note without a card unfolds in the held note's text, where it belongs.
    pub(super) fn unfold(&self, i: usize, to: Rect, held: Rect, held_to: Rect) -> Rect {
        let Some(l) = self.leg(i).filter(|l| !l.card.own) else {
            return self.at(i, to);
        };
        let y = held.y + (to.y - held_to.y);
        let x = lerp(held.x, held.x + (to.x - held_to.x), (l.u * 2.).min(1.));
        Rect {
            x,
            y,
            w: (held.x + held.w - (held_to.x + held_to.w - to.x - to.w) - x).max(1.),
            h: (to.h * l.u).min(held.below() - 8. - y).max(0.),
        }
    }
}

impl Leg<'_> {
    /// A sheet that is not its note's own card comes into sight as it leaves.
    pub(super) fn seen(self) -> f32 {
        if self.card.own {
            1.
        } else {
            (self.u * 5.).min(1.)
        }
    }

    /// How much of the card's words is seen: some of them still, when the page's own begin to show.
    fn old(self) -> f32 {
        1. - smooth(self.u / 0.45)
    }

    /// The card's size.
    pub(super) fn size(self) -> (f32, f32) {
        (self.card.rect.w, self.card.rect.h)
    }

    /// The left of the date, on its way to `to`.
    pub(super) fn left(self, to: f32) -> f32 {
        if self.card.own {
            lerp(self.card.pad, to, self.u)
        } else {
            to
        }
    }

    /// The words that were on the card go where they are, as the page's own come. `head`: where the
    /// page's begin.
    pub(super) fn old_words(self, words: Option<Div>, head: f32) -> Option<Div> {
        let seen = self.old();
        let words = words.filter(|_| self.card.own && seen > 0.)?;
        let (card, rect) = (self.card, self.card.rect);
        let foot = crate::folder_page::card_foot(rect.w);
        Some(
            div()
                .absolute()
                .left(px(card.pad))
                .top(px(lerp(card.text, head, self.u)))
                .w(px(rect.w - 2. * card.pad))
                .h(px((rect.h - card.text - foot).max(0.)))
                .overflow_hidden()
                .opacity(seen)
                .child(words.absolute().left_0().top(px(card.pad - card.text))),
        )
    }

    /// The title on its way, a word at a time: from its place on the card to its place on the
    /// sheet (`to`), where it is larger. A word that changes line goes, and comes back where it
    /// belongs. None where the sheet had no card of its own: its title comes with its text.
    pub(super) fn title(self, title: &str, to: &[Option<Rect>], row: bool) -> Vec<Div> {
        if self.card.own {
            title_words(self, title, to, row)
        } else {
            Vec::new()
        }
    }
}

/// The words of a title: what is between its spaces.
pub(super) fn words_of(title: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut from = 0;
    title.split(' ').filter_map(move |w| {
        let r = from..from + w.len();
        from = r.end + 1;
        (!w.is_empty()).then_some(r)
    })
}

/// A note card's title `w` wide: each of its words, and how far down the text begins.
fn card_title(title: &str, w: f32, window: &mut Window, cx: &mut App) -> (Vec<Option<P>>, f32) {
    let text = StyledText::new(title.to_owned());
    let layout = text.layout().clone();
    let el = div()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(FontWeight::BOLD)
        .child(text);
    let line = 20. * crate::themes::system_text_scale();
    let high = tall(el, w, window, cx).min(2. * line);
    let words = words_of(title)
        .map(|r| {
            let b = *boxes(&layout, title, r).first()?;
            (b.y < high - 1.).then_some([b.x, b.y + b.h / 2.])
        })
        .collect();
    (words, high + crate::folder_page::CARD_TITLE_AIR)
}

fn title_words(leg: Leg<'_>, title: &str, to: &[Option<Rect>], row: bool) -> Vec<Div> {
    let u = leg.u;
    let from = &leg.card.words;
    let first = |words: &mut dyn Iterator<Item = f32>| words.next().unwrap_or_default();
    let top = first(&mut from.iter().flatten().map(|p| p[1]));
    let to_top = first(&mut to.iter().flatten().map(|r| r.y));
    let size = if row {
        14.
    } else {
        (lerp(14., 16., u) * 2.).round() / 2.
    };
    let line = 22. * crate::themes::system_text_scale();
    words_of(title)
        .enumerate()
        .filter_map(|(i, r)| {
            let from = from.get(i).copied().flatten();
            let to = to.get(i).copied().flatten();
            let mid = |r: Rect| [r.x, r.y + r.h / 2.];
            let stays = from.zip(to).filter(|(a, b)| {
                let lines = |by: f32, h: f32| (by / h.max(1.)).round();
                lines(a[1] - top, line * 20. / 22.) == lines(b.y - to_top, b.h)
            });
            let ([x, y], seen) = match stays {
                Some((a, b)) => {
                    let b = mid(b);
                    ([lerp(a[0], b[0], u), lerp(a[1], b[1], u)], 1.)
                }
                None if u < 0.5 => (from?, 1. - u / 0.28),
                None => (mid(to?), (u - 0.66) / 0.3),
            };
            (seen > 0.).then(|| {
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y - line / 2.))
                    .text_size(px(size))
                    .line_height(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(c(Token::Ink))
                    .whitespace_nowrap()
                    .opacity(seen.min(1.))
                    .child(title[r].to_owned())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Grow, Phase, Point, Rect, behind, words_of};
    use crate::store::EntryKey;
    use web_time::{Duration, Instant};

    const FRAME: Duration = Duration::from_millis(16);

    fn grow(plain: bool) -> (Grow, Instant) {
        let mut g = Grow::new(plain);
        let now = crate::clock::now();
        assert!(g.waits(now));
        g.fit(vec![None; 7]);
        (g, now)
    }

    fn run(g: &mut Grow, now: &mut Instant, frames: usize) -> usize {
        for i in 0..frames {
            if !g.step(*now) {
                return i;
            }
            *now += FRAME;
        }
        frames
    }

    /// It ends, at its end, and then asks for no more frames; so does the way back.
    #[test]
    fn the_page_opens_and_goes_back_and_then_rests() {
        for plain in [false, true] {
            let (mut g, mut now) = grow(plain);
            assert!(run(&mut g, &mut now, 200) < 100);
            assert_eq!((g.phase, g.under(), g.lines), (Phase::Open, None, 1.));
            assert!(g.ways.iter().all(|w| w.p == 1.));
            assert!(!g.step(now) && g.flight().is_none());
            assert!(g.shut() && !g.shut());
            assert!(run(&mut g, &mut now, 200) < 100);
            assert!(g.left());
            assert_eq!(g.under(), Some(1.));
            assert!(plain || g.ways.iter().all(|w| w.p == 0.));
        }
    }

    /// A page that did not grow out of cards goes back into them from where it stands.
    #[test]
    fn a_page_that_is_there_goes_into_the_cards() {
        for plain in [false, true] {
            let mut g = Grow::open(plain);
            let mut now = crate::clock::now();
            assert!(g.under().is_none() && !g.moving());
            assert!(g.shut());
            g.fit(vec![None; 4]);
            assert!(g.ways.len() == 5 && g.ways.iter().all(|w| w.p == 1.));
            let frames = run(&mut g, &mut now, 200);
            assert!((5..100).contains(&frames), "{frames}");
            assert!(g.left());
        }
    }

    /// Turned round half way, no sheet jumps: each goes on from where it is.
    #[test]
    fn it_turns_round_where_it_is() {
        let (mut g, mut now) = grow(false);
        run(&mut g, &mut now, 8);
        let was: Vec<f32> = g.ways.iter().map(|w| w.p).collect();
        assert!(was.iter().any(|p| (0.1..0.9).contains(p)));
        assert!(g.shut());
        for _ in 0..200 {
            let before: Vec<f32> = g.ways.iter().map(|w| w.p).collect();
            if !g.step(now) {
                break;
            }
            now += FRAME;
            assert!(
                g.ways
                    .iter()
                    .zip(before)
                    .all(|(w, b)| (w.p - b).abs() < 0.12)
            );
        }
        assert!(g.left());
    }

    /// The card's words turn into the page's: at no moment is the sheet empty.
    #[test]
    fn a_sheet_has_words_all_the_way() {
        let (mut g, _) = grow(false);
        for i in 0..=100 {
            g.ways[0].p = i as f32 / 100.;
            let flight = g.flight().expect("on its way");
            let leg = flight.leg(0).expect("the held note");
            assert!(
                leg.old() + leg.text > 0.4,
                "{i}: {} {}",
                leg.old(),
                leg.text
            );
        }
    }

    /// Read again on the way, a note goes on from where it is and a new one comes with the rest.
    #[test]
    fn a_page_read_again_on_the_way_does_not_start_over() {
        let mut g = Grow::new(false);
        let row = |id: &str| Some(EntryKey::new("Notes", id));
        g.fit(vec![row("held"), row("a"), row("b")]);
        let mut now = crate::clock::now();
        run(&mut g, &mut now, 8);
        let (held, b) = (g.ways[0].p, g.ways[2].p);
        assert!(held > 0.1 && b != held);
        g.fit(vec![row("held"), row("b"), row("new")]);
        let ways: Vec<f32> = g.ways.iter().map(|w| w.p).collect();
        assert_eq!(ways[..3], [held, b, held]);
        assert_eq!(ways.len(), 4);
    }

    /// A page opened before its notes are known has the held note alone. They come from behind it, and
    /// it goes to where it belongs beside them.
    #[test]
    fn notes_that_come_later_come_from_behind_the_held_one() {
        let row = |id: &str| Some(EntryKey::new("Notes", id));
        let at = |x: f32| Rect {
            x,
            y: 20.,
            w: 300.,
            h: 400.,
        };
        for frames in [8, 200] {
            let mut g = Grow::new(false);
            let mut now = crate::clock::now();
            g.fit(vec![row("held")]);
            run(&mut g, &mut now, frames);
            assert_eq!(g.held(at(100.), Point::default()), at(100.));
            let held = g.ways[0].p;
            g.fit(vec![row("held"), row("a"), row("b")]);
            assert!(g.moving());
            let ways: Vec<f32> = g.ways.iter().map(|w| w.p).collect();
            assert_eq!(ways, [held, 0., 0., 0.]);
            assert_eq!(g.held(at(400.), Point::default()), at(100.));
            let from = g
                .flight()
                .expect("on its way")
                .beside(1, at(800.), at(100.));
            assert_eq!(from, behind(at(100.)));
            assert!(g.took(&EntryKey::new("Notes", "held")));
            assert!(!g.took(&EntryKey::new("Notes", "a")));

            run(&mut g, &mut now, 200);
            assert_eq!((g.phase, g.lines), (Phase::Open, 1.));
            assert_eq!(g.held(at(400.), Point::default()), at(400.));
            // from here each goes back into its own card
            assert!(g.shut() && g.cards.iter().all(|c| !c.late));
        }
    }

    /// The page never comes: the folder page does not stay for ever.
    #[test]
    fn it_does_not_wait_for_ever() {
        let mut g = Grow::new(false);
        let mut now = crate::clock::now();
        let frames = (0..200)
            .take_while(|_| {
                now += FRAME;
                g.waits(now)
            })
            .count();
        assert!((30..45).contains(&frames), "{frames}");
    }

    #[test]
    fn the_words_of_a_title_are_what_its_spaces_part() {
        let title = "Draw  the \u{201c}street\u{201d}, not";
        let words: Vec<&str> = words_of(title).map(|r| &title[r]).collect();
        assert_eq!(words, ["Draw", "the", "\u{201c}street\u{201d},", "not"]);
        assert_eq!(words_of("").count(), 0);
    }
}
