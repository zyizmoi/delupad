//! A pointer walked over a held drag, on a note laid out in a fixed-width face.
//! The rules that turn a pointer into a place are the editor's
//! (`apps/delu-pad/src/editor/text_drag.rs`): the same paragraph's preview read
//! from the paragraph without the run, and everywhere else the held picture,
//! read as drawn and taken back to the note.

use super::core::*;
use super::fuzz_tests::{Rng, report, run_seeds, seeds_from_env};
use crate::docxml::parse;
use crate::model::*;
use std::ops::Range;

/// Characters in a row, the width of one and the height of a row, in pixels.
const COLS: usize = 24;
const CHAR: f32 = 8.;
const ROW: f32 = 20.;
const GAP: f32 = 8.;
/// A list item's indent, the pointer's home slop and the walk's step.
const INDENT: f32 = 16.;
const HOME: f32 = 8.;
const STEP: f32 = 2.;

type Point = (f32, f32);

struct Para {
    id: BlockId,
    left: f32,
    top: f32,
    rows: Vec<Range<usize>>,
    text: RichText,
}

impl Para {
    fn bottom(&self) -> f32 {
        self.top + ROW * self.rows.len() as f32
    }

    /// The word edge nearest `p`, on the row under it (the first or last row
    /// when `p` is above or below).
    fn edge_near(&self, p: Point) -> usize {
        let row = (((p.1 - self.top) / ROW).floor().max(0.) as usize).min(self.rows.len() - 1);
        let range = self.rows[row].clone();
        let x_of =
            |o: usize| self.left + CHAR * self.text.text[range.start..o].chars().count() as f32;
        drop_points(&self.text)
            .into_iter()
            .filter(|&o| o >= range.start && o <= range.end)
            .min_by(|&a, &b| (x_of(a) - p.0).abs().total_cmp(&(x_of(b) - p.0).abs()))
            .unwrap_or(range.start)
    }

    fn point(&self, offset: usize) -> Point {
        let row = self
            .rows
            .iter()
            .position(|r| offset < r.end)
            .unwrap_or(self.rows.len() - 1);
        let chars = self.text.text[self.rows[row].start..offset].chars().count();
        (
            self.left + CHAR * chars as f32,
            self.top + ROW * row as f32 + ROW / 2.,
        )
    }
}

fn wrap(text: &str) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    while text[start..].chars().count() > COLS {
        let rest = &text[start..];
        let most = rest.char_indices().nth(COLS).map_or(rest.len(), |(i, _)| i);
        let cut = rest[..most].rfind(' ').map_or(most, |i| i + 1);
        rows.push(start..start + cut);
        start += cut;
    }
    rows.push(start..text.len());
    rows
}

fn layout(c: &Core) -> Vec<Para> {
    let mut top = 0.;
    c.units()
        .into_iter()
        .filter(|u| u.text && u.id != TITLE)
        .map(|u| {
            let text = c.text_of(u.id).cloned().unwrap_or_default();
            let list = c.block(u.id).is_some_and(|b| b.kind == BlockKind::Bullet);
            let para = Para {
                id: u.id,
                left: if list { INDENT } else { 0. },
                top,
                rows: wrap(&text.text),
                text,
            };
            top = para.bottom() + GAP;
            para
        })
        .collect()
}

/// The place under `p` in the note as laid out.
fn hit(page: &[Para], p: Point) -> Pos {
    let far = |a: &Para| (a.top - p.1).max(p.1 - a.bottom()).max(0.);
    let para = page
        .iter()
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .expect("a paragraph");
    Pos::new(para.id, para.edge_near(p))
}

/// What a note reads as: each paragraph's kind and words.
fn reads(c: &Core) -> Vec<(BlockKind, String)> {
    c.units()
        .into_iter()
        .filter(|u| u.text && u.id != TITLE)
        .filter_map(|u| c.block(u.id))
        .map(|b| (b.kind.clone(), b.text.text.clone()))
        .collect()
}

fn words(page: &[(BlockKind, String)]) -> Vec<&str> {
    page.iter()
        .flat_map(|(_, t)| t.split_whitespace())
        .collect()
}

struct Held {
    slot: Pos,
    frame: MoveFrame,
    view: Core,
}

struct Drag<'a> {
    note: &'a Core,
    source: (Pos, Pos),
    press: Point,
    /// The press relative to its paragraph's corner, when the run is inside one.
    press_para: Point,
    at: Point,
    /// The same paragraph's preview: `Some(None)` is the run's own place.
    preview: Option<Option<Held>>,
    /// The note's other places: `Some(None)` is a floating copy and no move.
    cross: Option<Option<Held>>,
}

impl<'a> Drag<'a> {
    fn new(note: &'a Core, source: (Pos, Pos), press: Point) -> Self {
        let para = layout(note)
            .into_iter()
            .find(|p| p.id == source.0.block)
            .expect("the source");
        Drag {
            note,
            source,
            press,
            press_para: (press.0 - para.left, press.1 - para.top),
            at: press,
            preview: None,
            cross: None,
        }
    }

    fn held(&self) -> Option<&Held> {
        match (&self.cross, &self.preview) {
            (Some(held), _) => held.as_ref(),
            (None, Some(held)) => held.as_ref(),
            _ => None,
        }
    }

    /// The note as it is drawn.
    fn drawn(&self) -> &Core {
        self.held().map_or(self.note, |h| &h.view)
    }

    fn plan(&self, slot: Pos) -> Option<Held> {
        let frame = self.note.plan_move_frame(self.source, slot)?;
        let view = self.note.after_move(&frame)?;
        Some(Held { slot, frame, view })
    }

    fn cross_slot(&self) -> Option<Pos> {
        // A pointer back at its press is home.
        if (self.at.0 - self.press.0).hypot(self.at.1 - self.press.1) <= HOME {
            return None;
        }
        match self.cross.as_ref().and_then(Option::as_ref) {
            Some(h) => h
                .frame
                .place_before(self.note, hit(&layout(&h.view), self.at))
                .or(Some(h.slot)),
            None => Some(hit(&layout(self.note), self.at)),
        }
    }

    fn preview_slot(&self) -> Option<Pos> {
        let (s, e) = self.source;
        let len = self.note.len_of(s.block);
        let page = layout(self.note);
        let para = page.iter().find(|p| p.id == s.block)?;
        let at = (self.at.0 - para.left, self.at.1 - para.top);
        if (at.0 - self.press_para.0).hypot(at.1 - self.press_para.1) <= HOME {
            return None;
        }
        let stable = [Pos::new(s.block, len), Pos::new(s.block, 0)]
            .into_iter()
            .find_map(|far| self.note.plan_move_frame(self.source, far))
            .and_then(|f| {
                f.stable
                    .iter()
                    .find(|(id, _)| *id == s.block)
                    .map(|(_, t)| t.clone())
            })
            .unwrap_or_else(|| para.text.clone());
        let run = e.offset - s.offset;
        let shift = stable.len() as isize - len as isize + run as isize;
        let bytes = stable.text.clone();
        let o = Para {
            id: s.block,
            left: para.left,
            top: para.top,
            rows: wrap(&bytes),
            text: stable,
        }
        .edge_near(self.at);
        let seam = if s.offset == 0 {
            0
        } else {
            (s.offset as isize + shift).max(0) as usize
        };
        let blank = |i: usize| bytes.as_bytes().get(i) == Some(&b' ');
        let space = if blank(seam) {
            Some(seam)
        } else {
            seam.checked_sub(1).filter(|&i| blank(i))
        };
        if o == seam || space.is_some_and(|k| o == k || o == k + 1) {
            return None;
        }
        let real = if o <= s.offset {
            o
        } else {
            (o as isize - shift + run as isize).max(0) as usize
        };
        let to = Pos::new(s.block, real);
        (!(s.offset..=e.offset).contains(&real) && self.note.can_move_range(self.source, to))
            .then_some(to)
    }

    fn move_to(&mut self, at: Point) {
        self.at = at;
        let (s, e) = self.source;
        let one = s.block == e.block;
        let on_source = one
            && layout(self.drawn())
                .iter()
                .any(|p| p.id == s.block && p.top <= at.1 && at.1 <= p.bottom())
            && (self.cross.as_ref().is_none_or(Option::is_none)
                || self.cross_slot().is_none_or(|p| p.block == s.block));
        if on_source {
            self.cross = None;
            let slot = self.preview_slot();
            self.preview = Some(slot.and_then(|to| self.plan(to)));
            return;
        }
        let slot = self.cross_slot();
        let kept = self.cross.take().flatten().filter(|h| Some(h.slot) == slot);
        self.cross = Some(kept.or_else(|| slot.and_then(|to| self.plan(to))));
        self.preview = None;
    }

    /// Walk to the point `to` names in the note as drawn, which the walk itself
    /// may change, until the pointer rests on it.
    fn walk(&mut self, to: impl Fn(&[Para]) -> Point) -> bool {
        for _ in 0..3000 {
            let goal = to(&layout(self.drawn()));
            let (dx, dy) = (goal.0 - self.at.0, goal.1 - self.at.1);
            let far = dx.hypot(dy);
            if far < 0.5 {
                return true;
            }
            let part = (STEP / far).min(1.);
            self.move_to((self.at.0 + dx * part, self.at.1 + dy * part));
            self.check_held();
        }
        false
    }

    /// A run over several paragraphs is never held where it reorders no word:
    /// that would only cut a paragraph.
    fn check_held(&self) {
        let (s, e) = self.source;
        let drawn = reads(self.drawn());
        let note = reads(self.note);
        if s.block != e.block && drawn != note {
            assert_ne!(words(&drawn), words(&note), "cut, not moved: {drawn:?}");
        }
    }

    /// What letting go at `to` leaves; the note as it is when that is no move.
    fn dropped(&self, to: Pos) -> Vec<(BlockKind, String)> {
        reads(self.plan(to).as_ref().map_or(self.note, |h| &h.view))
    }
}

/// Just past the last line's last word.
fn end_of_page(page: &[Para]) -> Point {
    let para = page.last().expect("a paragraph");
    (CHAR * (COLS + 2) as f32, para.point(para.text.len()).1)
}

fn start_of_page(page: &[Para]) -> Point {
    page[0].point(0)
}

/// Go to the end, the start and back to the press, from wherever the drag is.
fn reaches_everywhere(drag: &mut Drag<'_>, what: &str) {
    let note = drag.note;
    let units = layout(note);
    let (first, last) = (&units[0], &units[units.len() - 1]);
    for (name, goal, place) in [
        (
            "end",
            end_of_page as fn(&[Para]) -> Point,
            Pos::new(last.id, last.text.len()),
        ),
        ("start", start_of_page, Pos::new(first.id, 0)),
        ("end again", end_of_page, Pos::new(last.id, last.text.len())),
    ] {
        assert!(drag.walk(goal), "{what}: the {name} keeps running away");
        assert_eq!(
            reads(drag.drawn()),
            drag.dropped(place),
            "{what}: at the {name}, source {:?}, note {:#?}",
            drag.source,
            reads(note)
        );
    }
    let press = drag.press;
    assert!(drag.walk(|_| press), "{what}: home keeps running away");
    assert_eq!(
        reads(drag.drawn()),
        reads(note),
        "{what}: back at the press, source {:?}",
        drag.source
    );
}

/// Every word differs, so a held picture that reorders one shows it.
fn random_note(rng: &mut Rng) -> Core {
    let mut xml = String::from("<title>t</title>");
    let mut n = 0;
    for _ in 0..3 + rng.below(6) {
        let words = if rng.chance(50) {
            1 + rng.below(3)
        } else {
            6 + rng.below(14)
        };
        let text = (0..words)
            .map(|_| {
                n += 1;
                let word = rng.pick(&["a", "on", "sea", "tide", "shore.", "harbour", "lamp,"]);
                format!("{word}{n}")
            })
            .collect::<Vec<_>>()
            .join(" ");
        xml += &match rng.below(8) {
            0 => format!("<h2>{text}</h2>"),
            1 => format!("<ul><li>{text}</li><li>bay{n} {text}x</li></ul>"),
            _ => format!("<p>{text}</p>"),
        };
    }
    Core::new(parse(&xml).expect("a note"))
}

/// A run of whole words the move accepts, and a press on its first one.
fn random_run(c: &Core, rng: &mut Rng) -> Option<((Pos, Pos), Point)> {
    let page = layout(c);
    let a = rng.below(page.len());
    let b = if rng.chance(50) {
        a
    } else {
        (a + 1 + rng.below(2)).min(page.len() - 1)
    };
    let words = |t: &str| {
        let mut at = 0;
        t.split(' ')
            .map(|w| {
                let r = at..at + w.len();
                at = r.end + 1;
                r
            })
            .collect::<Vec<_>>()
    };
    let (from, till) = (words(&page[a].text.text), words(&page[b].text.text));
    let i = rng.below(from.len());
    let j = if a == b {
        i + rng.below(till.len() - i)
    } else {
        rng.below(till.len())
    };
    let source = (
        Pos::new(page[a].id, from[i].start),
        Pos::new(page[b].id, till[j].end),
    );
    let press = page[a].point(from[i].start);
    let page_end = Pos::new(page.last()?.id, page.last()?.text.len());
    [Pos::new(page[0].id, 0), page_end]
        .into_iter()
        .any(|to| c.can_move_range(source, to))
        .then_some((source, (press.0 + CHAR / 2., press.1)))
}

fn run_walk(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let note = random_note(&mut rng);
    let Some((source, press)) = random_run(&note, &mut rng) else {
        return;
    };
    let mut drag = Drag::new(&note, source, press);
    let what = format!("seed {seed}");
    for _ in 0..3 {
        // Somewhere over the page, then everywhere from there.
        let bottom = layout(drag.drawn()).last().map_or(0., Para::bottom);
        let spot = (
            rng.below(COLS) as f32 * CHAR,
            rng.below(bottom as usize) as f32,
        );
        assert!(drag.walk(|_| spot), "{what}: {spot:?} keeps running away");
        reaches_everywhere(&mut drag, &what);
    }
}

#[test]
fn a_walked_pointer_reaches_the_end_the_start_and_home() {
    let fails = run_seeds(seeds_from_env(300), run_walk);
    assert!(fails.is_empty(), "{}", report(&fails));
}

/// The run that starts a paragraph joins the one above, the held picture shows
/// it, and from there the pointer still gets home and everywhere else.
#[test]
fn a_sentence_joins_the_paragraph_above_and_can_still_leave() {
    let note = Core::new(
        parse("<title>t</title><p>Alpha one two.</p><p>Bravo three. Four five six.</p><p>Charlie.</p>")
            .expect("a note"),
    );
    let page = layout(&note);
    let (above, own) = (&page[0], &page[1]);
    let source = (Pos::new(own.id, 0), Pos::new(own.id, 12));
    let press = own.point(2);
    let mut drag = Drag::new(&note, source, press);
    // The end of the first paragraph as it is drawn.
    let join = |page: &[Para]| page[0].point(page[0].text.len());
    assert_eq!(above.id, page[0].id);
    assert!(drag.walk(join));
    let joined: Vec<String> = reads(drag.drawn()).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        joined,
        ["Alpha one two. Bravo three.", "Four five six.", "Charlie."]
    );
    assert!(drag.walk(|_| press));
    assert_eq!(reads(drag.drawn()), reads(&note));
    assert!(drag.walk(join));
    reaches_everywhere(&mut drag, "from the join");
}

/// A run over two paragraphs, walked past its own end to the end of the last
/// one: no paragraph is cut on the way, and the run arrives.
#[test]
fn a_run_walked_past_its_own_end_reaches_the_last_line() {
    let note = Core::new(
        parse(
            "<title>t</title><p>Alpha one two.</p><p>Bravo three four.</p><p>Charlie five six.</p>",
        )
        .expect("a note"),
    );
    let page = layout(&note);
    let source = (Pos::new(page[0].id, 6), Pos::new(page[1].id, 11));
    let press = page[0].point(11);
    let mut drag = Drag::new(&note, source, press);
    // Just after the run, where only the space before "four." lies between.
    let after = page[1].point(12);
    assert!(drag.walk(|_| after));
    assert_eq!(reads(drag.drawn()), reads(&note));
    assert!(drag.walk(end_of_page));
    let moved: Vec<String> = reads(drag.drawn()).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        moved.join(" "),
        "Alpha four. Charlie five six. one two. Bravo three"
    );
    assert!(drag.walk(|_| press));
    assert_eq!(reads(drag.drawn()), reads(&note));
}
