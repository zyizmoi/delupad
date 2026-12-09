//! The selection bar and handles drawn by the app (design-notes 11.7): the canvas has no native
//! ones. Pure geometry and the item lists live here; the layer in `layer.rs` draws them.

/// Selection bar height.
pub(crate) const BAR_H: f32 = 48.;
/// Gap between the first selected line and the bar.
pub(crate) const BAR_GAP: f32 = 22.;
/// The bar stays this far inside the viewport.
pub(crate) const EDGE: f32 = 8.;
/// A handle's hit area (44 px square) and drawn knob.
pub(crate) const HANDLE_HIT: f32 = 44.;
/// The handle's knob diameter.
pub(crate) const KNOB: f32 = 14.;
/// The handle's stem width.
pub(crate) const STEM: f32 = 2.;

/// What a bar button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum BarItem {
    /// Fill the selection in pear.
    Highlight,
    /// Highlight and write a note.
    Note,
    /// Copy.
    Copy,
    /// Cut.
    Cut,
    /// Paste.
    Paste,
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Wikilink.
    Link,
    /// Show the rest.
    More,
    /// Back from the rest.
    Back,
}

/// A bar item or a hairline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarSlot {
    /// A button.
    Item(BarItem),
    /// A separator.
    Sep,
}

/// The bar's contents. Highlight and Note come first because they are what this app is for, then
/// Copy; Cut, Paste, bold, italic and link sit on the bar on tablets and behind "more" on phones.
pub(crate) fn bar_slots(compact: bool, more_open: bool) -> Vec<BarSlot> {
    use BarItem::*;
    use BarSlot::{Item, Sep};
    if compact && more_open {
        return vec![
            Item(Back),
            Sep,
            Item(Cut),
            Item(Paste),
            Sep,
            Item(Bold),
            Item(Italic),
            Item(Link),
        ];
    }
    if compact {
        vec![Item(Highlight), Item(Note), Sep, Item(Copy), Item(More)]
    } else {
        vec![
            Item(Highlight),
            Item(Note),
            Sep,
            Item(Copy),
            Item(Cut),
            Item(Paste),
            Sep,
            Item(Bold),
            Item(Italic),
            Item(Link),
            Item(More),
        ]
    }
}

/// An estimate of an item's width, for centring the bar before it is laid out.
fn item_w(i: BarItem) -> f32 {
    match i {
        BarItem::Highlight => 114.,
        BarItem::Note => 80.,
        BarItem::Copy => 72.,
        BarItem::Cut => 62.,
        BarItem::Paste => 72.,
        BarItem::Bold | BarItem::Italic | BarItem::Link | BarItem::More | BarItem::Back => 44.,
    }
}

/// The estimated width of a bar.
pub(crate) fn bar_width(slots: &[BarSlot]) -> f32 {
    8. + slots
        .iter()
        .map(|s| match s {
            BarSlot::Item(i) => item_w(*i),
            BarSlot::Sep => 5.,
        })
        .sum::<f32>()
}

/// The bar's width in a viewport `view_w` wide, and whether it has to be tight: when the full bar
/// would not fit with its 8 px edges (a 320 px phone), Highlight shows only its marker glyph.
pub(crate) fn fit(slots: &[BarSlot], view_w: f32) -> (f32, bool) {
    let full = bar_width(slots);
    if full <= view_w - 2. * EDGE {
        return (full, false);
    }
    let w = 8.
        + slots
            .iter()
            .map(|s| match s {
                BarSlot::Item(i) => tight_item_w(*i),
                BarSlot::Sep => 5.,
            })
            .sum::<f32>();
    (w, true)
}

/// Highlight's width when only its glyph is shown.
pub(crate) const TIGHT_HIGHLIGHT_W: f32 = 44.;
/// A glyph button's width in the tight bar (a 320 px phone).
pub(crate) const TIGHT_ICON_W: f32 = 38.;

fn tight_item_w(i: BarItem) -> f32 {
    match i {
        BarItem::Highlight => TIGHT_HIGHLIGHT_W,
        BarItem::Bold | BarItem::Italic | BarItem::Link | BarItem::More | BarItem::Back => {
            TIGHT_ICON_W
        }
        other => item_w(other),
    }
}

/// Where the bar goes: its top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BarPlace {
    /// Left edge.
    pub(crate) x: f32,
    /// Top edge.
    pub(crate) y: f32,
    /// True when it had to go under the last line.
    pub(crate) below: bool,
}

/// Places the bar 22 px above the first selected line (below the last line if there is no room),
/// centred on the selection and kept 8 px inside the viewport.
///
/// `first_top` is the top of the first selected line, `last_bottom` the bottom of the last one
/// (plus the handle's knob, which hangs below it), `mid_x` the selection's horizontal centre.
pub(crate) fn place_bar(
    first_top: f32,
    last_bottom: f32,
    mid_x: f32,
    bar_w: f32,
    view_w: f32,
    top_limit: f32,
    bottom_limit: f32,
) -> BarPlace {
    let x = (mid_x - bar_w / 2.).min(view_w - bar_w - EDGE).max(EDGE);
    let above = first_top - BAR_GAP - BAR_H;
    if above >= top_limit + EDGE {
        return BarPlace {
            x,
            y: above,
            below: false,
        };
    }
    let below = last_bottom + BAR_GAP;
    let y = below.min(bottom_limit - BAR_H - EDGE).max(top_limit + EDGE);
    BarPlace { x, y, below: true }
}

/// Whether `p` is inside a handle's 44 px hit area centred on `c`.
pub(crate) fn handle_hit(p: (f32, f32), c: (f32, f32)) -> bool {
    (p.0 - c.0).abs() <= HANDLE_HIT / 2. && (p.1 - c.1).abs() <= HANDLE_HIT / 2.
}

/// Whether `p` is on the drawn knob at `c`: its 14 px circle with a finger's slack. A press here
/// is the handle's whatever is painted under it, so a still finger never waits for a lift.
pub(crate) fn knob_hit(p: (f32, f32), c: (f32, f32)) -> bool {
    let r = KNOB / 2. + 2.;
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    dx * dx + dy * dy <= r * r
}

/// The knob centres for a selection: the start knob sits above the first line, the end knob
/// below the last. `start` and `end` are caret (x, top) and line heights.
pub(crate) fn knob_centres(
    start: ((f32, f32), f32),
    end: ((f32, f32), f32),
) -> ((f32, f32), (f32, f32)) {
    let r = KNOB / 2.;
    (
        (start.0.0, start.0.1 - r - 1.),
        (end.0.0, end.0.1 + end.1 + r + 1.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_bar_is_highlight_note_copy_more() {
        use BarItem::*;
        let items: Vec<_> = bar_slots(true, false)
            .into_iter()
            .filter_map(|s| {
                if let BarSlot::Item(i) = s {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(items, vec![Highlight, Note, Copy, More]);
    }

    #[test]
    fn tablet_bar_adds_cut_paste_bold_italic_link() {
        use BarItem::*;
        let items: Vec<_> = bar_slots(false, false)
            .into_iter()
            .filter_map(|s| {
                if let BarSlot::Item(i) = s {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            items,
            vec![Highlight, Note, Copy, Cut, Paste, Bold, Italic, Link, More]
        );
    }

    #[test]
    fn phone_more_shows_the_rest() {
        let w = bar_slots(true, true);
        assert!(
            w.contains(&BarSlot::Item(BarItem::Cut))
                && w.contains(&BarSlot::Item(BarItem::Paste))
                && w.contains(&BarSlot::Item(BarItem::Back))
        );
        assert!(!w.contains(&BarSlot::Item(BarItem::Highlight)));
    }

    #[test]
    fn bar_sits_22_above_the_first_line() {
        let p = place_bar(300., 380., 200., 280., 390., 47., 844.);
        assert_eq!(p.y, 300. - 22. - 48.);
        assert!(!p.below);
    }

    #[test]
    fn bar_goes_below_when_there_is_no_room() {
        let p = place_bar(60., 120., 200., 280., 390., 47., 844.);
        assert!(p.below);
        assert_eq!(p.y, 120. + 22.);
    }

    #[test]
    fn bar_stays_8_inside_the_viewport() {
        assert_eq!(place_bar(300., 340., 10., 280., 390., 47., 844.).x, 8.);
        assert_eq!(
            place_bar(300., 340., 380., 280., 390., 47., 844.).x,
            390. - 280. - 8.
        );
    }

    #[test]
    fn handle_hit_area_is_44() {
        assert!(handle_hit((100., 100.), (121., 79.)));
        assert!(!handle_hit((100., 100.), (123., 100.)));
    }

    #[test]
    fn knobs_hang_outside_the_selection() {
        let (s, e) = knob_centres(((50., 100.), 30.), ((200., 140.), 30.));
        assert!(s.1 < 100.);
        assert!(e.1 > 170.);
    }
}
