//! The page turning into the Graph, and back. One value says how far it is, 0 the page and 1 the
//! Graph, so it turns round at any moment. The Graph's canvas draws the notes and the lines on the
//! way ([`super::super::from_page`]); the page's words go with their notes and fade over it.
//!
//! The history moves at once, in both directions: the way is only how the place that comes is drawn.

use std::rc::Rc;

use gpui::*;
use web_time::Instant;

use super::super::from_page::{self, FromPage, P};
use super::grow::{PLAIN, WAIT, smooth};
use super::plan::Rect;
use crate::sidebar_drag::Fade;
use crate::store::EntryKey;

pub(crate) struct Turn {
    pub(super) held: EntryKey,
    way: Fade,
    /// With less motion one fades into the other, and nothing travels.
    plain: bool,
    /// The page as it stands; none until it has been read again, on the way back.
    pub(super) from: Option<Rc<FromPage>>,
    age: f32,
    last: Option<Instant>,
    /// The window's size: another one ends the way, as every place on it is another.
    window: Option<Size<Pixels>>,
}

impl Turn {
    fn new(held: EntryKey, plain: bool, p: f32) -> Self {
        Self {
            held,
            way: Fade::new(p, 0., 0.),
            plain,
            from: None,
            age: 0.,
            last: None,
            window: None,
        }
    }

    pub(super) fn to_graph(held: EntryKey, plain: bool, from: FromPage) -> Self {
        let mut turn = Self::new(held, plain, 0.);
        turn.from = Some(Rc::new(from));
        turn.aim(true);
        turn
    }

    pub(super) fn to_page(held: EntryKey, plain: bool) -> Self {
        let mut turn = Self::new(held, plain, 1.);
        turn.aim(false);
        turn
    }

    /// Goes to the Graph or to the page from where it is.
    pub(super) fn aim(&mut self, graph: bool) {
        let Fade { p, v, .. } = self.way;
        // off at once from either end; turned round on the way it goes back faster
        let (k, c, v) = match graph {
            true => (169., 23.4, if p < 0.5 { v.max(4.5) } else { v }),
            false if p > 0.9 => (210., 29., v.min(-4.2)),
            false => (400., 40., v),
        };
        self.way = Fade::new(p, k, c);
        self.way.v = v;
        self.way.to = if graph { 1. } else { 0. };
    }

    pub(super) fn graph(&self) -> bool {
        self.way.to > 0.5
    }

    /// One frame on. False when it has arrived.
    pub(super) fn step(&mut self, now: Instant, window: Size<Pixels>) -> bool {
        if *self.window.get_or_insert(window) != window {
            return false;
        }
        let dt = self.last.replace(now).map_or(0., |l| {
            now.saturating_duration_since(l).as_secs_f32().min(0.05)
        });
        if self.from.is_none() {
            self.age += dt;
            return self.age < WAIT;
        }
        if self.plain {
            let by = dt / PLAIN;
            let p = self.way.p + if self.graph() { by } else { -by };
            self.way.p = p.clamp(0., 1.);
            return self.way.p != self.way.to;
        }
        self.way.step(dt) && (self.graph() || self.way.p > 0.)
    }

    /// How far the notes are, where they travel.
    pub(super) fn way(&self) -> Option<f32> {
        (!self.plain).then(|| self.way.unit())
    }

    /// What the Graph's canvas draws.
    pub(crate) fn picture(&self) -> Option<(Rc<FromPage>, f32)> {
        self.from.clone().zip(self.way())
    }

    /// How much is seen of what stands round the Graph: its chips, its panel, its buttons.
    pub(super) fn graph_seen(&self) -> f32 {
        let t = self.way.unit();
        if self.plain {
            t
        } else {
            smooth((t - 0.4) / 0.6)
        }
    }

    /// How much is seen of the page's chips.
    pub(super) fn page_seen(&self) -> f32 {
        let t = self.way.unit();
        1. - if self.plain { t } else { smooth(t / 0.5) }
    }

    /// How much is seen of the page's words.
    pub(super) fn words(&self) -> f32 {
        let t = self.way.unit();
        1. - if self.plain { t } else { smooth(t / 0.12) }
    }
}

/// Where the notes of the page are on their way, for the words on them.
pub(super) struct Going {
    pub(super) t: f32,
    /// From the page's pane to the canvas.
    pub(super) off: P,
    /// How high the canvas is.
    pub(super) tall: f32,
    /// The dot of the held note and of each other, on the canvas.
    pub(super) dots: Vec<Option<P>>,
}

impl Going {
    /// The sheet that stood at `r`, that of note `i`.
    pub(super) fn at(&self, i: usize, r: Rect) -> Rect {
        let y = r.y + self.off[1];
        let home = from_page::home([r.x + self.off[0], y, r.w, r.h], self.tall);
        let dot = self.dots.get(i).copied().flatten().map(|p| (p, 6.));
        let [x, top, w, h] = from_page::sheet_at(home, dot, self.t).rect;
        // a sheet taller than the pane closes from the part in sight, and its text starts above it
        let up = (y - home[1]) * w / home[2].max(1.);
        Rect {
            x: x - self.off[0],
            y: top + up - self.off[1],
            w,
            h: (h - up).max(0.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::from_page::FromPage;
    use super::{Going, Rect, Turn};
    use crate::store::EntryKey;
    use gpui::{px, size};
    use web_time::{Duration, Instant};

    /// Frames until it rests, at most `n`; how far it was at each.
    fn run(t: &mut Turn, now: &mut Instant, n: usize) -> Vec<f32> {
        let mut at = Vec::new();
        for _ in 0..n {
            *now += Duration::from_millis(16);
            let on = t.step(*now, size(px(900.), px(700.)));
            at.push(t.way.unit());
            if !on {
                break;
            }
        }
        at
    }

    fn turn(plain: bool) -> Turn {
        Turn::to_graph(EntryKey::new("Notes", "a"), plain, FromPage::default())
    }

    /// There in about half a second, and back; with less motion in a sixth of a second.
    #[test]
    fn it_goes_to_the_graph_and_back() {
        let mut now = crate::clock::now();
        for (plain, frames) in [(false, 60), (true, 13)] {
            let mut t = turn(plain);
            let there = run(&mut t, &mut now, 200);
            assert_eq!(there.last(), Some(&1.));
            assert!(there.len() <= frames, "{}", there.len());
            t.aim(false);
            let back = run(&mut t, &mut now, 200);
            assert_eq!(back.last(), Some(&0.));
            assert!(back.len() <= frames, "{}", back.len());
        }
    }

    #[test]
    fn it_turns_round_without_a_jump() {
        let mut now = crate::clock::now();
        let mut t = turn(false);
        let there = run(&mut t, &mut now, 9);
        let last = there[there.len() - 1];
        assert!(last > 0.2 && last < 1.);
        t.aim(false);
        let back = run(&mut t, &mut now, 200);
        assert!((back[0] - last).abs() < 0.12, "{last} {}", back[0]);
        assert_eq!(back.last(), Some(&0.));
    }

    /// The way back starts when the page is there, and does not wait for ever. A window of another
    /// size ends it.
    #[test]
    fn it_waits_for_the_page() {
        let mut now = crate::clock::now();
        let mut t = Turn::to_page(EntryKey::new("Notes", "a"), false);
        assert!(run(&mut t, &mut now, 10).iter().all(|p| *p == 1.));
        assert!(run(&mut t, &mut now, 200).len() < 40);
        t.from = Some(FromPage::default().into());
        assert!(!t.step(now, size(px(300.), px(700.))));
    }

    /// Words start where they stood on the page, also those of a note that begins above the pane.
    #[test]
    fn words_start_where_they_stood() {
        let mut going = Going {
            t: 0.,
            off: [0., 40.],
            tall: 700.,
            dots: vec![Some([500., 300.])],
        };
        let r = Rect {
            x: 20.,
            y: -300.,
            w: 360.,
            h: 900.,
        };
        let at = going.at(0, r);
        assert!((at.x - r.x).abs() < 0.01 && (at.y - r.y).abs() < 0.01 && at.w == r.w);
        going.t = 0.1;
        let at = going.at(0, r);
        assert!(at.w < r.w && at.x > r.x);
    }
}
