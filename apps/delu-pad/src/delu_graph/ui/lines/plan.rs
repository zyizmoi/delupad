//! Where the notes of the lines page stand: from the size of the pane and of each note to one
//! place for each. Numbers in, numbers out, in px from the pane's top left.

/// The pane the page has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stage {
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) phone: bool,
    /// What stays free at its bottom.
    pub(crate) foot: f32,
}

/// How wide the notes are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Columns {
    pub(crate) held: f32,
    pub(crate) other: f32,
    /// Notes on both sides of the held one, not only on its right.
    pub(crate) three: bool,
    gutter: f32,
    pad: f32,
    top: f32,
    bottom: f32,
    stage: Stage,
}

/// On a phone the related notes stand inside the held one, this far in: the lines run beside them.
pub(crate) const INSET: f32 = 34.;
/// Between two notes in one column.
const GAP: f32 = 16.;

impl Columns {
    pub(crate) fn of(stage: Stage, cards: usize, list: bool) -> Self {
        let Stage { w, h, phone, foot } = stage;
        let pad = if phone { 12. } else { 24. };
        let three = !phone && w >= 960. && (cards > 1 || cards > 0 && list);
        let gutter = if phone {
            0.
        } else {
            (w * 0.066).clamp(64., 92.)
        };
        let (held, other) = if phone {
            let held = w - 2. * pad;
            (held, held - INSET - 10.)
        } else if three {
            let held = (w * 0.32).clamp(320., 440.);
            (held, ((w - 2. * pad - 2. * gutter - held) / 2.).min(400.))
        } else {
            let one = ((w - 2. * pad - gutter) / 2.).min(440.);
            (one, one)
        };
        Self {
            held: held.max(1.),
            other: other.max(1.),
            three,
            gutter,
            pad,
            top: if phone { 10. } else { 16. },
            bottom: h - foot,
            stage,
        }
    }

    /// Where the lines of a phone run: the lane nearest the edge.
    pub(crate) fn lane(&self) -> f32 {
        self.pad + 10.
    }
}

/// The held note as measured.
#[derive(Debug, Clone, Default)]
pub(crate) struct HeldSize {
    /// Its title and header lines.
    pub(crate) head: f32,
    /// Each part of its text: its top in the text, and its height.
    pub(crate) parts: Vec<[f32; 2]>,
    /// The whole text.
    pub(crate) text: f32,
    /// The date below it.
    pub(crate) foot: f32,
}

impl HeldSize {
    fn tall(&self) -> f32 {
        self.head + self.text + self.foot
    }
}

/// A related note as measured, with the ends of its strongest line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardSize {
    pub(crate) tall: f32,
    /// The part of the held note the line leaves; none when it leaves the title.
    pub(crate) from: Option<usize>,
    /// Where the line leaves the held note and where it meets this one, from each note's top.
    pub(crate) held_y: f32,
    pub(crate) here_y: f32,
    /// Strongest relation first.
    pub(crate) rank: u8,
    /// Words at both ends.
    pub(crate) both: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    pub(crate) fn below(&self) -> f32 {
        self.y + self.h
    }
}

/// A related note's place, and whether it stands right of the held one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Spot {
    pub(crate) rect: Rect,
    pub(crate) right: bool,
}

/// Every note in its place, before any scrolling.
#[derive(Debug, Clone, Default)]
pub(crate) struct Placed {
    pub(crate) held: Rect,
    /// In the order they were given.
    pub(crate) cards: Vec<Spot>,
    pub(crate) list: Option<Spot>,
    /// Each part's top in the held note's text, once the related notes of a phone stand between.
    pub(crate) parts: Vec<f32>,
    /// How far the page scrolls.
    pub(crate) over: f32,
    over_side: f32,
    over_held: f32,
    /// How far down the held note to be, by how far down the page: the lines stay beside
    /// their notes.
    map: Vec<[f32; 2]>,
    top: f32,
    bottom: f32,
    phone: bool,
}

/// Puts every note in its place. `list` is the height of the list, when there is one.
pub(crate) fn place(c: &Columns, held: &HeldSize, cards: &[CardSize], list: Option<f32>) -> Placed {
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&cards[a], &cards[b]);
        a.held_y.total_cmp(&b.held_y).then(a.rank.cmp(&b.rank))
    });
    if c.stage.phone {
        phone(c, held, cards, &order, list)
    } else {
        wide(c, held, cards, order, list)
    }
}

/// One column: each related note stands right under the words of the held note it belongs to.
fn phone(
    c: &Columns,
    held: &HeldSize,
    cards: &[CardSize],
    order: &[usize],
    list: Option<f32>,
) -> Placed {
    const NEAR: f32 = 10.;
    let mut out = Placed {
        cards: vec![Spot::default(); cards.len()],
        parts: Vec::with_capacity(held.parts.len()),
        top: c.top,
        bottom: c.bottom,
        phone: true,
        ..Placed::default()
    };
    let x = c.pad + INSET;
    let put = |spots: &mut Vec<Spot>, y: &mut f32, among: &dyn Fn(&CardSize) -> bool| {
        let from = *y;
        for &i in order.iter().filter(|&&i| among(&cards[i])) {
            spots[i] = Spot {
                rect: Rect {
                    x,
                    y: c.top + *y,
                    w: c.other,
                    h: cards[i].tall,
                },
                right: true,
            };
            *y += cards[i].tall + NEAR;
        }
        if *y > from {
            *y += 8.;
        }
    };
    let mut moved = 0.;
    for (i, [top, tall]) in held.parts.iter().enumerate() {
        out.parts.push(top + moved);
        let start = held.head + top + moved + tall + 8.;
        let mut y = start;
        put(&mut out.cards, &mut y, &|k| k.from == Some(i));
        if y > start {
            moved += y - start + 8.;
        }
    }
    let mut y = held.head + held.text + moved + 2.;
    put(&mut out.cards, &mut y, &|k| k.from.is_none());
    if let Some(h) = list {
        out.list = Some(Spot {
            rect: Rect {
                x,
                y: c.top + y,
                w: c.other,
                h,
            },
            right: true,
        });
        y += h + 12.;
    }
    out.held = Rect {
        x: c.pad,
        y: c.top,
        w: c.held,
        h: y - 2. + held.foot,
    };
    out.over = (out.held.below() + 20. - c.stage.h).max(0.);
    out.over_side = out.over;
    out
}

/// The held note, with the notes that say something on one side and the list on the other; on a
/// narrower pane all of them on its right.
fn wide(
    c: &Columns,
    held: &HeldSize,
    cards: &[CardSize],
    mut order: Vec<usize>,
    list: Option<f32>,
) -> Placed {
    let room = c.bottom - c.top;
    let tall = held.tall().min(room);
    let own_side = c.three && list.is_some();
    let total: f32 = cards.iter().map(|k| k.tall + GAP).sum();
    let listed = list.unwrap_or(0.);
    let most = if own_side {
        total.max(listed)
    } else {
        (total + listed) / if c.three { 2. } else { 1. }
    };
    // more than fits: what has the most to say comes first, not what stands highest
    if most > room * 0.92 {
        order.sort_by_key(|&i| (!cards[i].both, cards[i].from.is_none()));
    }
    let across = if c.three {
        c.held + 2. * (c.gutter + c.other)
    } else {
        c.held + c.gutter + c.other
    };
    let x0 = (c.stage.w - across) / 2.;
    let held_x = if c.three { x0 + c.other + c.gutter } else { x0 };
    let right_x = held_x + c.held + c.gutter;
    let mut out = Placed {
        held: Rect {
            x: held_x,
            y: c.top,
            w: c.held,
            h: tall,
        },
        cards: vec![Spot::default(); cards.len()],
        parts: held.parts.iter().map(|p| p[0]).collect(),
        over_held: held.tall() - tall,
        top: c.top,
        bottom: c.bottom,
        ..Placed::default()
    };
    struct Column {
        x: f32,
        right: bool,
        h: f32,
        of: Vec<usize>,
    }
    let column = |x, right| Column {
        x,
        right,
        h: 0.,
        of: Vec::new(),
    };
    let mut columns = if own_side {
        vec![column(x0, false)]
    } else if c.three {
        vec![column(right_x, true), column(x0, false)]
    } else {
        vec![column(right_x, true)]
    };
    for i in order {
        let shortest = (1..columns.len()).fold(0, |a, b| {
            if columns[b].h < columns[a].h - 1. {
                b
            } else {
                a
            }
        });
        columns[shortest].h += cards[i].tall + GAP;
        columns[shortest].of.push(i);
    }
    let mut low = c.top;
    for col in &columns {
        let under = if own_side { 0. } else { listed };
        let fits = col.h - GAP + under <= room;
        let mut y = c.top;
        for &i in &col.of {
            let k = &cards[i];
            // beside the words it belongs to, where there is room to choose
            let beside = if fits { c.top + k.held_y - k.here_y } else { y };
            out.cards[i] = Spot {
                rect: Rect {
                    x: col.x,
                    y: y.max(beside),
                    w: c.other,
                    h: k.tall,
                },
                right: col.right,
            };
            y = out.cards[i].rect.below() + GAP;
        }
        if fits {
            let mut end = c.bottom - under;
            for &i in col.of.iter().rev() {
                let r = &mut out.cards[i].rect;
                r.y = r.y.min(end - r.h);
                end = r.y - GAP;
            }
        }
        for &i in &col.of {
            low = low.max(out.cards[i].rect.below());
        }
    }
    let mut last = low;
    if let Some(h) = list {
        let rect = Rect {
            x: right_x,
            y: if own_side || cards.is_empty() {
                c.top
            } else {
                low + GAP
            },
            w: c.other,
            h,
        };
        last = last.max(rect.below());
        out.list = Some(Spot { rect, right: true });
    }
    out.over_side = (last - c.bottom).max(0.);
    out.over = out.over_side.max(out.over_held);
    // Going down the notes, the held note keeps the words of each beside it.
    let mut stops: Vec<&usize> = columns.iter().flat_map(|c| &c.of).collect();
    stops.sort_by(|a, b| out.cards[**a].rect.y.total_cmp(&out.cards[**b].rect.y));
    out.map.push([c.top, held.head]);
    let mut deepest = held.head;
    for &i in stops {
        deepest = deepest.max(cards[i].held_y);
        out.map
            .push([out.cards[i].rect.y + cards[i].here_y, deepest]);
    }
    out.map.push([last.max(c.bottom), held.tall()]);
    out
}

impl Placed {
    /// How far the related notes and the held note's own text have moved up when the page is
    /// scrolled by `by`. Both start at 0 and are at their end when the page is.
    pub(crate) fn scrolled(&self, by: f32) -> (f32, f32) {
        let by = by.clamp(0., self.over);
        if self.phone || self.over <= 0. {
            return (by, 0.);
        }
        let t = by / self.over;
        let side = t * self.over_side;
        if self.over_held <= 0. || by < 1. {
            return (side, 0.);
        }
        if by >= self.over - 1. {
            return (side, self.over_held);
        }
        // the eye goes from the top of the pane to its bottom as the page goes to its end
        let eye = self.top + (self.bottom - self.top) * t;
        let at = eye + side;
        let i = self
            .map
            .iter()
            .position(|p| p[0] >= at)
            .unwrap_or(self.map.len() - 1)
            .max(1);
        let ([y0, d0], [y1, d1]) = (self.map[i - 1], self.map[i]);
        let deep = if y1 > y0 {
            d0 + (d1 - d0) * ((at - y0) / (y1 - y0)).clamp(0., 1.)
        } else {
            d1
        };
        (side, (deep - (eye - self.held.y)).clamp(0., self.over_held))
    }

    /// The scroll nearest to `by` that shows a related note at `r`, a place on the page at its top.
    pub(crate) fn reach(&self, r: &Rect, by: f32, h: f32) -> f32 {
        if self.over <= 0. || self.over_side <= 0. {
            return by;
        }
        let ratio = self.over_side / self.over;
        let side = (by * ratio).max(r.below() + 16. - h).min(r.y - 16.);
        side.clamp(0., self.over_side) / ratio
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Stage = Stage {
        w: 1104.,
        h: 810.,
        phone: false,
        foot: 16.,
    };

    fn held(parts: usize) -> HeldSize {
        HeldSize {
            head: 60.,
            parts: (0..parts).map(|i| [i as f32 * 108., 100.]).collect(),
            text: parts as f32 * 108.,
            foot: 36.,
        }
    }

    fn list(rows: usize) -> Option<f32> {
        (rows > 0).then_some(50. + rows as f32 * 54.)
    }

    fn card(part: usize, tall: f32) -> CardSize {
        CardSize {
            tall,
            from: Some(part),
            held_y: 60. + part as f32 * 108. + 40.,
            here_y: 80.,
            rank: 0,
            both: true,
        }
    }

    fn all(p: &Placed) -> Vec<Rect> {
        p.cards.iter().chain(&p.list).map(|s| s.rect).collect()
    }

    fn apart(rects: &[Rect]) {
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.below() <= b.y || b.below() <= a.y,
                    "{a:?} {b:?}"
                );
            }
        }
    }

    /// Every pane, few notes and many: no note stands on another, and all of them are on the pane.
    #[test]
    fn no_note_covers_another() {
        for (w, h) in [(1104., 810.), (819., 1240.), (1600., 700.), (640., 600.)] {
            for n in 0..=6 {
                for rows in [0, 3, 20] {
                    let stage = Stage { w, h, ..WIDE };
                    let c = Columns::of(stage, n, rows > 0);
                    let cards: Vec<_> =
                        (0..n).map(|i| card(i % 3, 150. + 20. * i as f32)).collect();
                    let p = place(&c, &held(4), &cards, list(rows));
                    let mut rects = all(&p);
                    rects.push(p.held);
                    apart(&rects);
                    assert!(
                        rects
                            .iter()
                            .all(|r| r.x >= 0. && r.x + r.w <= w && r.y >= 0.)
                    );
                    let low = rects.iter().map(Rect::below).fold(0., f32::max);
                    assert!(
                        low - p.scrolled(p.over).0 <= h,
                        "the last note can be reached"
                    );
                }
            }
        }
    }

    #[test]
    fn what_is_said_stands_left_and_the_list_right_on_a_wide_pane() {
        let c = Columns::of(WIDE, 3, true);
        assert!(c.three);
        let p = place(
            &c,
            &held(4),
            &[card(0, 150.), card(1, 150.), card(2, 150.)],
            list(8),
        );
        assert!(p.cards.iter().all(|s| !s.right && s.rect.x < p.held.x));
        assert!(p.list.is_some_and(|l| l.right && l.rect.x > p.held.x));
        // no list: a note on each side
        let c = Columns::of(WIDE, 2, false);
        let p = place(&c, &held(4), &[card(0, 150.), card(1, 150.)], None);
        assert_ne!(p.cards[0].right, p.cards[1].right);
        // narrower: all of them right
        let c = Columns::of(Stage { w: 819., ..WIDE }, 3, true);
        assert!(!c.three);
        let p = place(&c, &held(4), &[card(0, 150.); 3], list(8));
        assert!(p.cards.iter().chain(&p.list).all(|s| s.right));
    }

    #[test]
    fn a_note_stands_beside_the_words_it_belongs_to_when_there_is_room() {
        let c = Columns::of(Stage { w: 819., ..WIDE }, 1, false);
        let k = card(2, 150.);
        let p = place(&c, &held(4), &[k], None);
        assert_eq!(p.cards[0].rect.y + k.here_y, p.held.y + k.held_y);
        assert_eq!(p.over, 0.);
    }

    /// The page goes from its top to its end without a jump back, and the held note with it.
    #[test]
    fn scrolling_takes_the_held_note_to_its_end_with_the_others() {
        let c = Columns::of(WIDE, 6, true);
        let cards: Vec<_> = (0..6).map(|i| card(i * 2, 260.)).collect();
        let p = place(&c, &held(14), &cards, list(20));
        assert!(p.over > 0. && p.over_held > 0.);
        assert_eq!(p.scrolled(0.), (0., 0.));
        assert_eq!(p.scrolled(p.over), (p.over_side, p.over_held));
        assert_eq!(p.scrolled(p.over + 500.), p.scrolled(p.over));
        let mut was = 0.;
        for i in 0..=100 {
            let by = p.over * i as f32 / 100.;
            let (side, _) = p.scrolled(by);
            assert!(side >= was);
            was = side;
        }
        // the keyboard goes to the last note and back to the first: each is whole in the pane
        let mut by = 0.;
        for r in [p.cards[5].rect, p.cards[0].rect] {
            by = p.reach(&r, by, c.stage.h);
            let side = p.scrolled(by).0;
            assert!(r.y - side >= 0. && r.below() - side <= c.stage.h + 0.5);
        }
    }

    #[test]
    fn on_a_phone_each_note_stands_under_its_words() {
        let stage = Stage {
            w: 390.,
            h: 700.,
            phone: true,
            foot: 12.,
        };
        let c = Columns::of(stage, 3, true);
        let title = CardSize {
            from: None,
            held_y: 20.,
            ..card(0, 90.)
        };
        let cards = [card(1, 150.), title, card(0, 120.)];
        let p = place(&c, &held(3), &cards, list(5));
        apart(&all(&p));
        let y = |i: usize| p.cards[i].rect.y;
        let part = |i: usize| p.held.y + 60. + p.parts[i];
        assert!(y(2) >= part(0) + 100. && y(2) + 120. <= part(1));
        assert!(y(0) >= part(1) + 100. && y(0) + 150. <= part(2));
        assert!(y(1) >= part(2) + 100.);
        assert!(
            p.list
                .is_some_and(|l| l.rect.y >= y(1) + 90. && l.rect.below() <= p.held.below())
        );
        assert_eq!(p.scrolled(30.), (30., 0.));
    }
}
