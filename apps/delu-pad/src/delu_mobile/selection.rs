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
    /// Copy the whole note.
    CopyAll,
    /// Cut.
    Cut,
    /// Paste.
    Paste,
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Opens the link step (Link to a note / Link to a website).
    LinkStep,
    /// Link to another note (the picker; wraps the selection as its label).
    LinkNote,
    /// Link to a website (the address panel).
    LinkWeb,
    /// Formatting, behind Aa.
    Aa,
    /// Back from the format group.
    Back,
    /// Attach the armed Detached notes to this selection.
    AttachHere,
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
/// Copy, Paste (only when the clipboard has something; it replaces the selection) in Android's own
/// order (Cut, Copy, Paste, Select all), Copy all and Aa; Aa opens the format group (Cut, Paste, bold, italic, Link) at every
/// width, and Link opens a second step with the two link kinds spelled out: two full labels cannot
/// join Cut, Paste, B and I in one phone-width row. Copy all sits on the closed bar so copying the
/// whole note is one tap whatever is selected; at 360 px the bar holds it by going tight
/// ([`fit`]: Highlight shows only its glyph, every closed-bar target stays 48 wide).
pub(crate) fn bar_slots(
    format_open: bool,
    link_open: bool,
    attach_here: bool,
    paste: bool,
) -> Vec<BarSlot> {
    use BarItem::*;
    use BarSlot::{Item, Sep};
    if attach_here {
        // Detached notes are armed for the words now being selected: Attach
        // here first, then the app's own two, lean enough for 320 px.
        return vec![Item(AttachHere), Sep, Item(Highlight), Item(Note)];
    }
    if format_open && link_open {
        return vec![Item(Back), Sep, Item(LinkNote), Item(LinkWeb)];
    }
    if format_open {
        return vec![
            Item(Back),
            Sep,
            Item(Cut),
            Item(Paste),
            Sep,
            Item(Bold),
            Item(Italic),
            Item(LinkStep),
        ];
    }
    let mut slots = vec![Item(Highlight), Item(Note), Sep, Item(Copy)];
    if paste {
        slots.push(Item(Paste));
    }
    slots.extend([Item(CopyAll), Item(Aa)]);
    slots
}

/// `slots` for a selection from the title or a code block, without what plain text cannot take:
/// no link from it, and with the whole selection inside (`all_plain`) no highlight, note or
/// formatting either. Copy, Copy all, Cut, Paste and Aa stay.
pub(crate) fn for_plain_text(slots: Vec<BarSlot>, all_plain: bool) -> Vec<BarSlot> {
    use BarItem::*;
    let mut kept: Vec<BarSlot> = Vec::with_capacity(slots.len());
    for s in slots {
        let dead = match s {
            BarSlot::Item(LinkStep | LinkNote | LinkWeb) => true,
            BarSlot::Item(Highlight | Note | Bold | Italic) => all_plain,
            BarSlot::Item(_) => false,
            // no hairline first, or next to another
            BarSlot::Sep => matches!(kept.last(), None | Some(BarSlot::Sep)),
        };
        if !dead {
            kept.push(s);
        }
    }
    if kept.last() == Some(&BarSlot::Sep) {
        kept.pop();
    }
    kept
}

/// The bar a caret alone gets (a long press on an empty line or an empty note), when the
/// clipboard has something: Paste, as Android's own text menu offers it there.
pub(crate) fn caret_slots() -> Vec<BarSlot> {
    vec![BarSlot::Item(BarItem::Paste)]
}

/// An estimate of an item's width, for centring the bar before it is laid out: the label at
/// 14.5 semibold, at the system's text size, plus its 22 px of padding, with a few px of slack
/// (measured in the UI font: "Copy" 36, "Copy all" 55, "Highlight" 62, "Note" 34).
fn item_w(i: BarItem) -> f32 {
    // what is not text, and the label at the normal text size
    let (rest, label) = match i {
        BarItem::Highlight => (52., 62.),
        BarItem::Note => (46., 34.),
        BarItem::Copy => (26., 36.),
        BarItem::CopyAll => (27., 55.),
        BarItem::Cut => (26., 36.),
        BarItem::Paste => (28., 36.),
        BarItem::LinkStep => (22., 34.),
        BarItem::LinkNote => (22., 92.),
        BarItem::LinkWeb => (22., 112.),
        BarItem::Bold | BarItem::Italic | BarItem::Aa | BarItem::Back => (44., 0.),
        BarItem::AttachHere => (22., 83.),
    };
    rest + label * crate::themes::system_text_scale()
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

/// How much the bar gives up to fit its viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarTight {
    /// Every label shown.
    Roomy,
    /// Highlight shows only its marker glyph (the pear tile alone reads as Highlight); the
    /// closed bar's glyph buttons keep the full 48 target. The format group's glyphs go to
    /// [`TIGHT_ICON_W`] so it still fits a 320 px phone.
    Tight,
    /// Note too shows only its bubble glyph, for viewports under 360 px.
    Minimum,
    /// The last step, for a narrow viewport at large text: the words keep less air.
    Squeezed,
}

/// The bar's width in a viewport `view_w` wide, and how tight it has to be: the full bar when it
/// fits with its 8 px edges, else [`BarTight::Tight`], else [`BarTight::Minimum`], else
/// [`BarTight::Squeezed`]. The closed
/// bar (Highlight · Note · Copy · Copy all · Aa) is roomy at 411 px, tight at 360, minimum at
/// 320, with no closed-bar target under 48 at any of them.
pub(crate) fn fit(slots: &[BarSlot], view_w: f32) -> (f32, BarTight) {
    fn width(slots: &[BarSlot], item: fn(BarItem) -> f32) -> f32 {
        8. + slots
            .iter()
            .map(|s| match s {
                BarSlot::Item(i) => item(*i),
                BarSlot::Sep => 5.,
            })
            .sum::<f32>()
    }
    let full = bar_width(slots);
    if full <= view_w - 2. * EDGE {
        return (full, BarTight::Roomy);
    }
    let tight = width(slots, tight_item_w);
    if tight <= view_w - 2. * EDGE {
        return (tight, BarTight::Tight);
    }
    let minimum = width(slots, minimum_item_w);
    if minimum <= view_w - 2. * EDGE {
        return (minimum, BarTight::Minimum);
    }
    let squeezed = width(slots, squeezed_item_w);
    // the link step's two labels take a second line in what the viewport has
    let wraps = slots
        .iter()
        .any(|s| matches!(s, BarSlot::Item(BarItem::LinkNote | BarItem::LinkWeb)));
    let squeezed = if wraps {
        squeezed.min(view_w - 2. * EDGE)
    } else {
        squeezed
    };
    (squeezed, BarTight::Squeezed)
}

/// The side padding of a word in the bar, and in a squeezed one.
pub(crate) const PAD_W: f32 = 11.;
/// See [`PAD_W`].
pub(crate) const SQUEEZED_PAD_W: f32 = 6.;

fn squeezed_item_w(i: BarItem) -> f32 {
    let w = minimum_item_w(i);
    match i {
        BarItem::Copy
        | BarItem::CopyAll
        | BarItem::Cut
        | BarItem::Paste
        | BarItem::LinkNote
        | BarItem::LinkWeb => (w - 2. * (PAD_W - SQUEEZED_PAD_W) - 4.).max(48.),
        _ => w,
    }
}

/// Highlight's width when only its glyph is shown: the 48 target (24 tile in 12 px padding).
pub(crate) const TIGHT_HIGHLIGHT_W: f32 = 48.;
/// Aa's width in a tight closed bar: the 48 target, not the format group's tight glyph.
pub(crate) const TIGHT_AA_W: f32 = 48.;
/// Note's width in a minimum bar: the 48 target with only its glyph shown.
pub(crate) const MINIMUM_NOTE_W: f32 = 48.;
/// A format-group glyph button's width in a tight bar (a 320 px phone).
pub(crate) const TIGHT_ICON_W: f32 = 38.;

fn tight_item_w(i: BarItem) -> f32 {
    match i {
        BarItem::Highlight => TIGHT_HIGHLIGHT_W,
        BarItem::Aa => TIGHT_AA_W,
        BarItem::Bold | BarItem::Italic | BarItem::LinkStep => TIGHT_ICON_W,
        other => item_w(other),
    }
}

fn minimum_item_w(i: BarItem) -> f32 {
    if i == BarItem::Note {
        MINIMUM_NOTE_W
    } else {
        tight_item_w(i)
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
/// GPUI's `anchored` (`zed:crates/gpui/src/elements/anchored.rs`, which Zed's popovers use), it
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

/// The start knob's centre for a selection end: above its line. `start` is caret (x, top)
/// and line height.
pub(crate) fn knob_centre_start(start: ((f32, f32), f32)) -> (f32, f32) {
    (start.0.0, start.0.1 - KNOB / 2. - 1.)
}

/// The end knob's centre for a selection end: below its line. `end` is caret (x, top) and
/// line height.
pub(crate) fn knob_centre_end(end: ((f32, f32), f32)) -> (f32, f32) {
    (end.0.0, end.0.1 + end.1 + KNOB / 2. + 1.)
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
    fn closed_bar_is_highlight_note_copy_copy_all_aa_at_every_width() {
        use BarItem::*;
        assert_eq!(
            items_of(bar_slots(false, false, false, false)),
            vec![Highlight, Note, Copy, CopyAll, Aa]
        );
    }

    /// With something on the clipboard Paste joins the closed bar between Copy and Copy all, as
    /// Android's own menu orders Copy, Paste, Select all; without, the bar is as it was. A caret
    /// alone gets Paste only.
    #[test]
    fn paste_joins_the_closed_bar_only_when_the_clipboard_has_something() {
        use BarItem::*;
        assert_eq!(
            items_of(bar_slots(false, false, false, true)),
            vec![Highlight, Note, Copy, Paste, CopyAll, Aa]
        );
        assert_eq!(items_of(caret_slots()), vec![Paste]);
        // Never on the format group's other steps, which have their own.
        assert_eq!(
            items_of(bar_slots(true, true, false, true)),
            vec![Back, LinkNote, LinkWeb]
        );
        // A 390 or 411 px phone holds it with Highlight at its mark; a 320 px one cannot, and
        // the touch layer leaves Paste off there (the closed bar's 48 targets come first).
        for view in [411., 390.] {
            let (w, _) = fit(&bar_slots(false, false, false, true), view);
            assert!(
                w <= view - 2. * EDGE,
                "closed bar with Paste in {view}: {w}"
            );
        }
        let (w, _) = fit(&bar_slots(false, false, false, true), 320.);
        assert!(w > 320. - 2. * EDGE, "{w}");
    }

    /// A title or a code block offers nothing that cannot work there, and no hairline is left
    /// hanging.
    #[test]
    fn plain_text_is_offered_no_link_highlight_or_formatting() {
        use BarItem::*;
        use BarSlot::{Item, Sep};
        assert_eq!(
            for_plain_text(bar_slots(false, false, false, true), true),
            vec![Item(Copy), Item(Paste), Item(CopyAll), Item(Aa)]
        );
        assert_eq!(
            for_plain_text(bar_slots(true, false, false, true), true),
            vec![Item(Back), Sep, Item(Cut), Item(Paste)]
        );
        // from plain text into the body: the body takes a highlight and bold, but no link starts
        assert_eq!(
            for_plain_text(bar_slots(true, false, false, true), false),
            vec![
                Item(Back),
                Sep,
                Item(Cut),
                Item(Paste),
                Sep,
                Item(Bold),
                Item(Italic)
            ]
        );
    }

    fn width_at(slots: &[BarSlot], tight: BarTight) -> Vec<(BarItem, f32)> {
        slots
            .iter()
            .filter_map(|s| match s {
                BarSlot::Item(i) => Some((
                    *i,
                    match tight {
                        BarTight::Roomy => item_w(*i),
                        BarTight::Tight => tight_item_w(*i),
                        BarTight::Minimum => minimum_item_w(*i),
                        BarTight::Squeezed => squeezed_item_w(*i),
                    },
                )),
                BarSlot::Sep => None,
            })
            .collect()
    }

    /// Large text makes the words wider: the bar gives up more to stay on the screen.
    #[test]
    fn the_closed_bar_fits_320_and_360_at_large_text() {
        let slots = bar_slots(false, false, false, false);
        crate::themes::set_system_text_scale(1.3);
        for (view, want) in [(360., BarTight::Minimum), (320., BarTight::Squeezed)] {
            let (w, tight) = fit(&slots, view);
            assert_eq!(tight, want, "{view}: {w}");
            assert!(w <= view - 2. * EDGE, "{view}: {w}");
        }
        crate::themes::set_system_text_scale(1.);
    }

    /// The closed bar at phone widths: roomy on a 411 px phone (Pixel-class), tight at 360
    /// (Highlight glyph-only, Note keeps its label), minimum at 320 — inside the viewport at
    /// every width, with no closed-bar item under the 48 target.
    #[test]
    fn the_closed_bar_fits_360_and_320_with_48_targets() {
        let slots = bar_slots(false, false, false, false);
        let (w, tight) = fit(&slots, 411.);
        assert_eq!(tight, BarTight::Roomy, "411 px keeps every label: {w}");
        assert!(w <= 411. - 2. * EDGE, "{w}");

        let (w, tight) = fit(&slots, 360.);
        assert_eq!(tight, BarTight::Tight, "360 px goes tight: {w}");
        assert!(w <= 360. - 2. * EDGE, "tight bar fits 360: {w}");
        assert!(
            w > 320. - 2. * EDGE,
            "tight alone is not the 320 answer: {w}"
        );

        let (w, tight) = fit(&slots, 320.);
        assert_eq!(tight, BarTight::Minimum, "320 px goes minimum: {w}");
        assert!(w <= 320. - 2. * EDGE, "minimum bar fits 320: {w}");

        for view in [411., 390., 360., 320.] {
            let (w, tight) = fit(&slots, view);
            assert!(w <= view - 2. * EDGE, "closed bar in {view}: {w}");
            // The 48 target binds where the bar is tight (360 and under, the widths this
            // file's phone design covers); roomy keeps Aa's long-standing 44 glyph.
            if tight != BarTight::Roomy {
                for (item, iw) in width_at(&slots, tight) {
                    assert!(
                        iw >= 48.,
                        "{item:?} is {iw} wide in {view} ({tight:?}), under the 48 target"
                    );
                }
            }
        }
    }

    /// The other bars keep fitting 320 as before: the format group tight (glyphs at the
    /// tight width), the link step tight.
    #[test]
    fn the_format_and_link_bars_still_fit_320() {
        for (format_open, link_open) in [(true, false), (true, true)] {
            let slots = bar_slots(format_open, link_open, false, false);
            let (w, tight) = fit(&slots, 320.);
            assert!(
                w <= 320. - 2. * EDGE,
                "format={format_open} link={link_open} in 320: {w}"
            );
            assert_ne!(tight, BarTight::Roomy, "320 is tight for the group bars");
        }
    }

    #[test]
    fn aa_open_shows_the_rest() {
        use BarItem::*;
        assert_eq!(
            items_of(bar_slots(true, false, false, false)),
            vec![Back, Cut, Paste, Bold, Italic, LinkStep]
        );
        assert_eq!(
            items_of(bar_slots(true, true, false, false)),
            vec![Back, LinkNote, LinkWeb],
            "the link step spells both link kinds out"
        );
    }

    /// At large text the link step squeezes its two labels like the bar's other words, and
    /// wraps them where even that is too wide.
    #[test]
    fn the_link_bar_fits_320_and_360_at_large_text() {
        let slots = bar_slots(true, true, false, false);
        crate::themes::set_system_text_scale(1.3);
        for view in [360., 320.] {
            let (w, tight) = fit(&slots, view);
            assert_eq!(tight, BarTight::Squeezed, "{view}: {w}");
            assert!(w <= view - 2. * EDGE, "{view}: {w}");
        }
        // 360 holds both labels on one line, so its width is what they measure, not the view's
        assert!(fit(&slots, 360.).0 < 360. - 2. * EDGE);
        crate::themes::set_system_text_scale(1.);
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
        let s = knob_centre_start(((50., 100.), 30.));
        let e = knob_centre_end(((200., 140.), 30.));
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
        place_bar(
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
    fn place_card_prefers_above_then_flips_below() {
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
    fn place_card_pins_inside_when_neither_side_fits() {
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
    fn place_card_clamps_inside_the_chrome_cut_view() {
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
