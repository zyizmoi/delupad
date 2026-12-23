//! What a drawn frame must not do, read from GPUI's paint records (vendor patch 0196): no pixels
//! and no stored numbers, so a new screen is held to the same rules the day it is added.

use super::known::{MAY_END_SHORT, SCROLLS, SMALLER, TALL_LINES};
use gpui::{Bounds, PaintRecord, Painted, Pixels};

/// The least hit area of a control under a finger, on each side (Apple's 44 pt). The design asks
/// for 48 (design-notes 11.5) and allows 44 for some marks, so 44 is what nothing may go under.
const TOUCH: f32 = 43.5;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Rect {
    fn of(b: Bounds<Pixels>) -> Self {
        Rect {
            left: f32::from(b.left()),
            top: f32::from(b.top()),
            right: f32::from(b.right()),
            bottom: f32::from(b.bottom()),
        }
    }
    fn width(self) -> f32 {
        self.right - self.left
    }
    fn height(self) -> f32 {
        self.bottom - self.top
    }
    fn meet(self, o: Rect) -> Rect {
        Rect {
            left: self.left.max(o.left),
            top: self.top.max(o.top),
            right: self.right.min(o.right),
            bottom: self.bottom.min(o.bottom),
        }
    }
    fn empty(self) -> bool {
        self.width() <= 0.5 || self.height() <= 0.5
    }
    /// Whether `o` is inside this, give or take a pixel.
    fn holds(self, o: Rect) -> bool {
        o.left >= self.left - 1.
            && o.top >= self.top - 1.
            && o.right <= self.right + 1.
            && o.bottom <= self.bottom + 1.
    }
    fn holds_centre_of(self, o: Rect) -> bool {
        let (x, y) = ((o.left + o.right) / 2., (o.top + o.bottom) / 2.);
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// The window a frame was drawn in, and what the scene knows about it.
pub(super) struct Frame<'a> {
    pub size: (f32, f32),
    /// The height of the on-screen keyboard over the window's bottom; 0 with none.
    pub keyboard: f32,
    /// A finger is the pointer.
    pub touch: bool,
    /// The selector of the dialog, sheet or menu the scene is about, when it is about one.
    pub root: Option<&'a str>,
    /// Words that mark text as the writer's own, which may be shortened or broken: the app's
    /// own words may not.
    pub theirs: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rule {
    CutOff,
    PastBox,
    LabelCut,
    WordBroken,
    Overlap,
    SmallTarget,
    UnderKeyboard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Fault {
    pub rule: Rule,
    pub control: String,
    pub what: String,
}

fn visible(rec: &PaintRecord, window: Rect) -> Rect {
    Rect::of(rec.bounds).meet(Rect::of(rec.clip)).meet(window)
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(32) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s,
    }
}

/// What a person would call it: its words, then the selector it stands in.
fn name(rec: &PaintRecord, on_top: &[&PaintRecord]) -> String {
    let words = match &rec.what {
        Painted::Text { text, source, .. } => short(
            source
                .as_ref()
                .map_or(text.as_ref(), |(full, _)| full.as_ref()),
        ),
        _ => {
            let bounds = Rect::of(rec.bounds);
            let inside: Vec<&str> = on_top
                .iter()
                .filter_map(|o| match &o.what {
                    Painted::Text { text, .. } if bounds.holds_centre_of(Rect::of(o.bounds)) => {
                        Some(text.as_ref())
                    }
                    _ => None,
                })
                .take(2)
                .collect();
            short(&inside.join(" "))
        }
    };
    match (words.is_empty(), rec.path.last()) {
        (false, Some(at)) => format!("“{words}” ({at})"),
        (false, None) => format!("“{words}”"),
        // the page holds many nameless things: say where this one is
        (true, Some(at)) if at == "page" => format!(
            "page at {:.0},{:.0}",
            f32::from(rec.bounds.left()),
            f32::from(rec.bounds.top())
        ),
        (true, Some(at)) => at.clone(),
        (true, None) => format!(
            "the control at {:.0},{:.0}",
            f32::from(rec.bounds.left()),
            f32::from(rec.bounds.top())
        ),
    }
}

/// Every rule, over one frame's records in paint order.
pub(super) fn check(records: &[PaintRecord], frame: &Frame<'_>) -> Vec<Fault> {
    let window = Rect {
        left: 0.,
        top: 0.,
        right: frame.size.0,
        bottom: frame.size.1,
    };
    // What a cover was painted over is not on the screen: a page under a dialog's scrim.
    let mut drawn: Vec<(usize, &PaintRecord)> = Vec::new();
    let mut covers: Vec<(usize, Rect)> = Vec::new();
    for (at, rec) in records.iter().enumerate() {
        if matches!(rec.what, Painted::Cover) {
            let cover = visible(rec, window);
            if !cover.empty() {
                drawn.retain(|(_, under)| {
                    let seen = visible(under, window);
                    seen.empty() || !cover.holds_centre_of(seen)
                });
                covers.push((at, cover));
            }
        } else {
            drawn.push((at, rec));
        }
    }
    let on_top: Vec<&PaintRecord> = drawn.iter().map(|(_, rec)| *rec).collect();

    let theirs = |s: &str| frame.theirs.iter().any(|word| s.contains(word));
    let mut faults = Vec::new();
    for &rec in &on_top {
        let mut fault = |rule, what: String| {
            faults.push(Fault {
                rule,
                control: name(rec, &on_top),
                what,
            });
        };
        let bounds = Rect::of(rec.bounds);
        let in_root = frame.root.is_some_and(|r| rec.path.iter().any(|p| p == r));
        let (across, down) = rec.scrolls;
        let down = down
            || SCROLLS
                .iter()
                .any(|(name, _)| rec.path.iter().any(|p| p == name));
        if visible(rec, window).empty() {
            // Off the window: a fault only for what the scene opened to be seen.
            if in_root && !across && !down && !bounds.empty() {
                fault(Rule::CutOff, "off the screen".into());
            }
            continue;
        }
        let clip = Rect::of(rec.clip).meet(window);
        let is_control = matches!(rec.what, Painted::Control { .. });
        let boxed = matches!(
            rec.what,
            Painted::Text {
                source: Some(_),
                ..
            }
        );
        if !across {
            let (left, right) = (clip.left - bounds.left, bounds.right - clip.right);
            let (over, side, at_window) = if right >= left {
                (right, "right", clip.right >= window.right - 0.5)
            } else {
                (left, "left", clip.left <= window.left + 0.5)
            };
            if over > 1. {
                let edge = if at_window { "the window" } else { "its box" };
                fault(
                    Rule::CutOff,
                    format!("cut off by {over:.0} px at the {side} of {edge}"),
                );
            }
        }
        if !down && (is_control || boxed) {
            let over = (clip.top - bounds.top).max(bounds.bottom - clip.bottom);
            if over > 2. {
                fault(
                    Rule::CutOff,
                    format!("cut off by {over:.0} px top or bottom"),
                );
            }
        }
        match &rec.what {
            Painted::Text {
                text,
                source,
                breaks,
            } => {
                let full = source.as_ref().map(|(full, _)| full.as_ref());
                if let Some((full, held)) = source {
                    let held = Rect::of(*held);
                    let past = (bounds.right - held.right).max(held.left - bounds.left);
                    if past > 1.5 && !across {
                        fault(
                            Rule::PastBox,
                            format!("text runs {past:.0} px past its box"),
                        );
                    }
                    let may = MAY_END_SHORT.iter().any(|(words, _)| full.contains(words));
                    if text.contains('…') && !full.contains(text.as_ref()) && !theirs(full) && !may
                    {
                        fault(Rule::LabelCut, format!("label cut to “{text}”"));
                    }
                }
                if !theirs(full.unwrap_or(text)) {
                    for &at in breaks {
                        let (Some(head), Some(tail)) = (text.get(..at), text.get(at..)) else {
                            continue;
                        };
                        if head.ends_with(char::is_alphanumeric)
                            && tail.starts_with(char::is_alphanumeric)
                        {
                            let head: String = head.chars().rev().take(8).collect();
                            let head: String = head.chars().rev().collect();
                            let tail: String = tail.chars().take(8).collect();
                            fault(
                                Rule::WordBroken,
                                format!("word broken across lines: “{head}|{tail}”"),
                            );
                        }
                    }
                }
            }
            Painted::Control { hit } => {
                let hit = Rect::of(*hit);
                let (width, height) = SMALLER
                    .iter()
                    .find(|(prefix, ..)| rec.path.iter().any(|p| p.starts_with(prefix)))
                    .map_or((TOUCH, TOUCH), |&(_, width, height, _)| {
                        (width - 0.5, height - 0.5)
                    });
                if frame.touch && (hit.width() < width || hit.height() < height) {
                    fault(
                        Rule::SmallTarget,
                        format!(
                            "touch target {:.0}×{:.0} px, under 44",
                            hit.width(),
                            hit.height()
                        ),
                    );
                }
                if frame.keyboard > 0.
                    && in_root
                    && !down
                    && bounds.bottom > window.bottom - frame.keyboard + 1.
                {
                    fault(Rule::UnderKeyboard, "under the keyboard".into());
                }
            }
            Painted::Cover => {}
        }
    }

    // Two things of a kind side by side must not share space; one inside another is its part.
    for (i, &(first, a)) in drawn.iter().enumerate() {
        for &(second, b) in &drawn[i + 1..] {
            let slack = match (&a.what, &b.what) {
                (Painted::Text { .. }, Painted::Text { .. }) => 3.,
                (Painted::Control { .. }, Painted::Control { .. }) => 1.5,
                _ => continue,
            };
            let (seen_a, seen_b) = (visible(a, window), visible(b, window));
            if seen_a.empty() || seen_b.empty() {
                continue;
            }
            let shared = seen_a.meet(seen_b);
            let tall = |r: &PaintRecord| {
                TALL_LINES
                    .iter()
                    .any(|(name, _)| r.path.iter().any(|p| p.ends_with(name)))
            };
            if matches!(a.what, Painted::Text { .. }) && tall(a) && tall(b) {
                continue;
            }
            // a popover lies over what is under it, painted a ground or not
            let popover =
                |r: &PaintRecord| r.path.iter().find(|p| p.starts_with("popover:")).cloned();
            if popover(a) != popover(b) {
                continue;
            }
            // a menu over part of a line hides that part: the two are not side by side
            let hidden = covers
                .iter()
                .any(|&(at, cover)| at > first && at < second && !cover.meet(shared).empty());
            if !hidden
                && shared.width() > 1.5
                && shared.height() > slack
                && !Rect::of(a.bounds).holds(Rect::of(b.bounds))
                && !Rect::of(b.bounds).holds(Rect::of(a.bounds))
            {
                faults.push(Fault {
                    rule: Rule::Overlap,
                    control: name(a, &on_top),
                    what: format!(
                        "overlaps {} by {:.0}×{:.0} px",
                        name(b, &on_top),
                        shared.width(),
                        shared.height()
                    ),
                });
            }
        }
    }
    faults
}
