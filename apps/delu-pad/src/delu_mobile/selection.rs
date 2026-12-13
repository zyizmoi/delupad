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
    /// Check the selection with Delu.
    CheckMe,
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
    /// Formatting, behind Aa.
    Aa,
    /// Back from the format group.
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
/// Copy and Aa; Aa opens the format group (Cut, Paste, bold, italic, link) at every width.
pub(crate) fn bar_slots(format_open: bool) -> Vec<BarSlot> {
    use BarItem::*;
    use BarSlot::{Item, Sep};
    if format_open {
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
    vec![
        Item(Highlight),
        Item(Note),
        Sep,
        Item(Copy),
        Item(CheckMe),
        Item(Aa),
    ]
}

/// An estimate of an item's width, for centring the bar before it is laid out.
fn item_w(i: BarItem) -> f32 {
    match i {
        BarItem::Highlight => 114.,
        BarItem::Note => 80.,
        BarItem::CheckMe => 96.,
        BarItem::Copy => 72.,
        BarItem::Cut => 62.,
        BarItem::Paste => 72.,
        BarItem::Bold | BarItem::Italic | BarItem::Link | BarItem::Aa | BarItem::Back => 44.,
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
        BarItem::CheckMe => TIGHT_ICON_W,
        BarItem::Bold | BarItem::Italic | BarItem::Link | BarItem::Aa | BarItem::Back => {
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

/// The rectangle the bar must stay inside, in window coordinates: the editor viewport
/// with app chrome cut away (the top bar above, the dock, status bar or on-screen
/// keyboard below). Horizontally it is the text column when the bar fits there, else
/// the editor pane. The bar keeps [`EDGE`] px inside it on every side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BarView {
    /// Left edge.
    pub(crate) left: f32,
    /// Right edge.
    pub(crate) right: f32,
    /// Top edge.
    pub(crate) top: f32,
    /// Bottom edge.
    pub(crate) bottom: f32,
}

/// Places the selection bar beside the selection, never over chrome. This is the one
/// placement both bars share (the desktop floating toolbar and the touch bar): like
/// GPUI's `anchored` (vendor/zed `elements/anchored.rs`, which Zed's popovers use), it
/// prefers the side above the selection, flips below when that side overflows, and
/// snaps inside the bounds -- but the bounds here are the editor viewport with chrome
/// cut away, not the window, so flipping and snapping cannot cover the top bar.
///
/// Above needs `gap` px between the bar and the first selected line inside the view;
/// failing that, below the last line with the same gap. When neither fits (a selection
/// taller than the view), the bar pins inside the view at the edge the caret (`head_y`)
/// is on. Horizontally it centres on `mid_x`, clamped `EDGE` px inside the view; a bar
/// wider or taller than the view aligns to the view's left/top edge, as `anchored` does.
///
/// `first_top` is the top of the first selected line, `last_bottom` the bottom of the
/// last one (plus the touch handle's knob, which hangs below it, on touch).
pub(crate) fn place_bar(
    first_top: f32,
    last_bottom: f32,
    head_y: f32,
    mid_x: f32,
    bar_w: f32,
    bar_h: f32,
    gap: f32,
    view: BarView,
) -> BarPlace {
    let x = (mid_x - bar_w / 2.)
        .min((view.right - bar_w - EDGE).max(view.left + EDGE))
        .max(view.left + EDGE);
    let top_lim = view.top + EDGE;
    let bot_lim = view.bottom - EDGE;
    let above_y = first_top - gap - bar_h;
    if above_y >= top_lim {
        return BarPlace {
            x,
            y: above_y,
            below: false,
        };
    }
    let below_y = last_bottom + gap;
    if below_y + bar_h <= bot_lim {
        return BarPlace {
            x,
            y: below_y,
            below: true,
        };
    }
    // Neither side fits: pin at the caret's edge. A bar taller than the view aligns
    // to its top, the only edge that keeps its start reachable.
    if bot_lim - bar_h < top_lim {
        return BarPlace {
            x,
            y: top_lim,
            below: head_y > (view.top + view.bottom) / 2.,
        };
    }
    if head_y < (view.top + view.bottom) / 2. {
        BarPlace {
            x,
            y: top_lim,
            below: false,
        }
    } else {
        BarPlace {
            x,
            y: bot_lim - bar_h,
            below: true,
        }
    }
}

/// Places a tour card beside its anchor, never over chrome: the same geometry
/// as [`place_bar`], against the same chrome-cut view. The caller checks the
/// result does not intersect the anchor itself (a pinned card can, over a tall
/// anchor) and skips the stop instead of drawing.
pub(crate) fn place_card(
    anchor_top: f32,
    anchor_bottom: f32,
    head_y: f32,
    mid_x: f32,
    card_w: f32,
    card_h: f32,
    gap: f32,
    view: BarView,
) -> BarPlace {
    place_bar(
        anchor_top,
        anchor_bottom,
        head_y,
        mid_x,
        card_w,
        card_h,
        gap,
        view,
    )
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

    fn items_of(slots: Vec<BarSlot>) -> Vec<BarItem> {
        slots
            .into_iter()
            .filter_map(|s| {
                if let BarSlot::Item(i) = s {
                    Some(i)
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn closed_bar_is_highlight_note_copy_checkme_aa_at_every_width() {
        use BarItem::*;
        assert_eq!(
            items_of(bar_slots(false)),
            vec![Highlight, Note, Copy, CheckMe, Aa]
        );
    }

    #[test]
    fn aa_open_shows_the_rest() {
        use BarItem::*;
        assert_eq!(
            items_of(bar_slots(true)),
            vec![Back, Cut, Paste, Bold, Italic, Link]
        );
    }

    /// The phone view below a 47 px top bar: left 0, right 390, top 47, bottom 844.
    fn phone_view() -> BarView {
        BarView {
            left: 0.,
            right: 390.,
            top: 47.,
            bottom: 844.,
        }
    }

    fn place(first_top: f32, last_bottom: f32, head_y: f32, mid_x: f32) -> BarPlace {
        place_bar(
            first_top,
            last_bottom,
            head_y,
            mid_x,
            280.,
            BAR_H,
            BAR_GAP,
            phone_view(),
        )
    }

    #[test]
    fn bar_sits_22_above_the_first_line() {
        let p = place(300., 380., 300., 200.);
        assert_eq!(p.y, 300. - 22. - 48.);
        assert!(!p.below);
    }

    #[test]
    fn bar_goes_below_when_there_is_no_room() {
        let p = place(60., 120., 60., 200.);
        assert!(p.below);
        assert_eq!(p.y, 120. + 22.);
    }

    #[test]
    fn bar_flips_below_when_above_would_only_clear_the_window_top() {
        // The owner's screenshot: the first line sits 30 px under the top bar, so the
        // above spot (y=20) clears the window's top edge but covers the top bar.
        let p = place(90., 120., 90., 200.);
        assert!(p.below);
        assert_eq!(p.y, 120. + 22.);
    }

    #[test]
    fn bar_stays_8_inside_the_view() {
        assert_eq!(place(300., 340., 300., 10.).x, 8.);
        assert_eq!(place(300., 340., 300., 380.).x, 390. - 280. - 8.);
        // A view that starts at the editor column clamps there, not at the window edge.
        let view = BarView {
            left: 100.,
            right: 700.,
            top: 47.,
            bottom: 844.,
        };
        let p = place_bar(300., 340., 300., 10., 280., BAR_H, BAR_GAP, view);
        assert_eq!(p.x, 108.);
    }

    #[test]
    fn a_selection_taller_than_the_view_pins_at_the_carets_edge() {
        // Neither side fits between the top bar (47) and the keyboard (524): the
        // caret's edge decides.
        let view = BarView {
            left: 0.,
            right: 390.,
            top: 47.,
            bottom: 524.,
        };
        let at_bottom = place_bar(60., 520., 520., 200., 280., BAR_H, BAR_GAP, view);
        assert_eq!(at_bottom.y, 524. - 8. - BAR_H);
        assert!(at_bottom.below);
        let at_top = place_bar(60., 520., 60., 200., 280., BAR_H, BAR_GAP, view);
        assert_eq!(at_top.y, 47. + 8.);
        assert!(!at_top.below);
    }

    #[test]
    fn a_view_shorter_than_the_bar_aligns_it_to_the_top() {
        let view = BarView {
            left: 0.,
            right: 390.,
            top: 47.,
            bottom: 100.,
        };
        let p = place_bar(60., 90., 60., 200., 280., BAR_H, BAR_GAP, view);
        assert_eq!(p.y, 47. + 8.);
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

    /// A tour card (320x120) in the phone view: above its anchor when it fits, below when it does not.
    fn card_place(
        anchor_top: f32,
        anchor_bottom: f32,
        head_y: f32,
        mid_x: f32,
        view: BarView,
    ) -> BarPlace {
        place_card(
            anchor_top,
            anchor_bottom,
            head_y,
            mid_x,
            320.,
            120.,
            12.,
            view,
        )
    }

    #[test]
    fn joyride_place_card_prefers_above_then_flips_below() {
        let view = phone_view();
        let above = card_place(400., 440., 400., 200., view);
        assert_eq!(above.y, 400. - 12. - 120.);
        assert!(!above.below);
        // A first-line anchor under the top bar: above would cover the bar, so it flips.
        let below = card_place(60., 100., 60., 200., view);
        assert!(below.below);
        assert_eq!(below.y, 100. + 12.);
    }

    #[test]
    fn joyride_place_card_pins_inside_when_neither_side_fits() {
        let view = BarView {
            left: 0.,
            right: 390.,
            top: 47.,
            bottom: 524.,
        };
        let at_bottom = card_place(60., 520., 520., 200., view);
        assert_eq!(at_bottom.y, 524. - 8. - 120.);
        let at_top = card_place(60., 520., 60., 200., view);
        assert_eq!(at_top.y, 47. + 8.);
    }

    #[test]
    fn joyride_place_card_clamps_inside_the_chrome_cut_view() {
        // A 320 card on a 390 view keeps 8 px inside; on a narrower desktop column it aligns to that column.
        assert_eq!(card_place(300., 340., 300., 10., phone_view()).x, 8.);
        assert_eq!(
            card_place(300., 340., 300., 380., phone_view()).x,
            390. - 320. - 8.
        );
        let view = BarView {
            left: 248.,
            right: 868.,
            top: 44.,
            bottom: 900.,
        };
        assert_eq!(card_place(300., 340., 300., 260., view).x, 248. + 8.);
    }
}
