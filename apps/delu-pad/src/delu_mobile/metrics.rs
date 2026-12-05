//! Per-layout metrics from design-notes 11.2: the type scale, the document columns and the
//! block spacing. Pure functions of the [`Layout`] and the pane width, so the web build and
//! native Android lay the page out the same way. [`Layout::Wide`] has none: the desktop
//! anatomy of section 4 stays as it is.

use super::Layout;

/// Type sizes and line heights (logical px) for one layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TypeScale {
    /// Body text.
    pub(crate) prose: f32,
    /// Body line height.
    pub(crate) prose_line: f32,
    /// H2.
    pub(crate) h2: f32,
    /// H2 line height.
    pub(crate) h2_line: f32,
    /// The note title.
    pub(crate) title: f32,
    /// Title line height.
    pub(crate) title_line: f32,
    /// Callout text.
    pub(crate) callout: f32,
    /// Gap above a paragraph, title-to-props, props-to-body and the other block gaps.
    pub(crate) spacing: Spacing,
}

/// Vertical gaps between blocks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spacing {
    /// Under the title.
    pub(crate) title_below: f32,
    /// Under the chips row.
    pub(crate) props_below: f32,
    /// Above a paragraph.
    pub(crate) para: f32,
    /// Above an H2.
    pub(crate) h2: f32,
    /// Above a callout, a to-do list.
    pub(crate) boxed: f32,
}

/// The type scale for a layout (`None` for [`Layout::Wide`], which keeps the theme's own).
///
/// ```ignore
/// assert_eq!(type_scale(Layout::Compact).unwrap().prose, 17.5);
/// assert!(type_scale(Layout::Wide).is_none());
/// ```
pub(crate) fn type_scale(layout: Layout) -> Option<TypeScale> {
    match layout {
        Layout::Compact => Some(TypeScale {
            prose: 17.5,
            prose_line: 17.5 * 1.52,
            h2: 21.,
            h2_line: 21. * 1.2,
            title: 29.,
            title_line: 29. * 1.08,
            callout: 16.5,
            spacing: Spacing {
                title_below: 8.,
                props_below: 14.,
                para: 13.,
                h2: 22.,
                boxed: 16.,
            },
        }),
        Layout::Medium | Layout::Expanded => Some(TypeScale {
            prose: 19.,
            prose_line: 19. * 1.55,
            h2: 23.,
            h2_line: 23. * 1.2,
            title: 34.,
            title_line: 34. * 1.08,
            callout: 18.,
            spacing: Spacing {
                title_below: 10.,
                props_below: 26.,
                para: 16.,
                h2: 31.,
                boxed: 20.,
            },
        }),
        Layout::Wide => None,
    }
}

/// The note header's padding above the title, below the chips row and above the chips (design-notes
/// 11.2; the mockup's `.doc` padding and `row--title`, `row--props` margins). `None` for Wide.
pub(crate) fn header_pad() -> Option<(f32, f32, f32)> {
    let t = current_scale()?;
    let top = if current() == Layout::Compact {
        6.
    } else {
        22.
    };
    Some((top, t.spacing.props_below, t.spacing.title_below))
}

/// Which margin the layout shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarginShape {
    /// The marginalia column of the desktop (a 340 px column; 280 to 340 on Expanded).
    Column,
    /// One kind glyph per note beside the text; the note opens in the flow or in a sheet.
    Gutter,
}

/// The layout's margin shape: the column where there is room (Wide, and Expanded with the
/// library closed), the glyph gutter everywhere else (design-notes 11.4).
///
/// The Connections panel takes the margin's place beside the text (idea-visualisation spec §6.2):
/// while it is open the margin is the glyph gutter, so the 620 measure never shrinks for chrome.
/// The workspace computes this once per frame, from the frame's own panel state, and records it
/// ([`set_shape`]); the editor and the top bar read that one value.
pub(crate) fn margin_shape(
    layout: Layout,
    library_pinned: bool,
    connections_panel: bool,
) -> MarginShape {
    match layout {
        Layout::Wide if !connections_panel => MarginShape::Column,
        Layout::Expanded if !library_pinned && !connections_panel => MarginShape::Column,
        _ => MarginShape::Gutter,
    }
}

/// The page's horizontal anatomy inside the editor pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Columns {
    /// Left edge of the text.
    pub(crate) text_x: f32,
    /// Width of the text.
    pub(crate) text_w: f32,
    /// Left edge of the margin (gutter or column).
    pub(crate) margin_x: f32,
    /// Width of the margin.
    pub(crate) margin_w: f32,
}

/// Gutter width on a phone and a tablet (see [`super::gutter`]).
const GUTTER_PHONE: f32 = 32.;
const GUTTER_TABLET: f32 = 44.;
const HANDLE_PHONE: f32 = 32.;
const HANDLE_TABLET: f32 = 48.;
/// Extra measure for the tablet text column: the mockup's 620 px fits "numbers" on the line the browser
/// breaks after it; our glyph advances differ by a fraction of a pixel, so give the line a little room (8 px).
const WRAP_SLACK: f32 = 8.;

/// The columns for `layout` in a pane `pane_w` wide (design-notes 11.2). `None` for Wide, which
/// the editor lays out itself.
///
/// - Compact: handle 32, text = width - 64, gutter 32.
/// - Medium (gutter): the composition of handle 48, text, gap 8 and gutter 44 is centred; the
///   text is `clamp(440, width - 132, 620)`.
/// - Expanded with the margin column: pad 56, handle 48, text 540 to 620, gap 32 to 52, margin
///   280 to 340. With the library pinned the gutter composition is centred in what is left.
pub(crate) fn columns(layout: Layout, pane_w: f32, shape: MarginShape) -> Option<Columns> {
    match (layout, shape) {
        (Layout::Wide, _) => None,
        (Layout::Compact, _) => {
            let text_w = (pane_w - HANDLE_PHONE - GUTTER_PHONE).max(1.);
            Some(Columns {
                text_x: HANDLE_PHONE,
                text_w,
                margin_x: HANDLE_PHONE + text_w,
                margin_w: GUTTER_PHONE,
            })
        }
        (_, MarginShape::Gutter) => {
            let text_w = (pane_w - 132.)
                .clamp(440., 620.)
                .min((pane_w - HANDLE_TABLET - 8. - GUTTER_TABLET).max(1.));
            let whole = HANDLE_TABLET + text_w + 8. + GUTTER_TABLET;
            let left = ((pane_w - whole) / 2.).max(0.);
            Some(Columns {
                text_x: left + HANDLE_TABLET,
                text_w: text_w + WRAP_SLACK,
                margin_x: left + HANDLE_TABLET + text_w + 8.,
                margin_w: GUTTER_TABLET,
            })
        }
        (_, MarginShape::Column) => {
            // 56 left pad, 72 right pad; what is left is shared by text, gap and margin
            let room = pane_w - 56. - HANDLE_TABLET - 72.;
            let (text_w, gap, margin_w) = if room >= 620. + 44. + 340. {
                (620., 44., 340.)
            } else {
                // squeeze the margin first (to 280), then the gap (to 32), then the text (to 540)
                let margin_w = (room - 620. - 44.).clamp(280., 340.);
                let gap = (room - 620. - margin_w).clamp(32., 44.);
                let text_w = (room - gap - margin_w).clamp(540., 620.);
                (text_w, gap, margin_w)
            };
            let text_x = 56. + HANDLE_TABLET;
            Some(Columns {
                text_x,
                text_w: text_w + WRAP_SLACK,
                margin_x: text_x + text_w + gap,
                margin_w,
            })
        }
    }
}

thread_local! {
    static SCROLLED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The scroll position the page asked for (`?scroll=<px>`, dev builds) while it has not yet been applied
/// to the document `key`; `None` once done or when absent.
pub(crate) fn scroll_pending(key: &str) -> Option<f32> {
    let y = super::scroll_override()?;
    SCROLLED.with(|s| (s.borrow().as_deref() != Some(key)).then_some(y))
}

/// The requested scroll was applied to `key`.
pub(crate) fn scroll_done(key: &str) {
    SCROLLED.with(|s| *s.borrow_mut() = Some(key.to_owned()));
}

// The frame state below is per thread: the UI thread is the only one that draws, and render tests
// (one window per test thread) then cannot see each other's layout.
thread_local! {
    static TOUCH_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True once, on the first frame of a touch layout: the library starts closed there (the design's
/// writing frames have it away; the top bar toggle opens it).
pub(crate) fn first_touch_frame() -> bool {
    !TOUCH_INIT.with(|c| c.replace(true))
}

thread_local! {
    static INFLOW: std::cell::Cell<Option<(u64, f32)>> = const { std::cell::Cell::new(None) };
}

/// The note open in the flow: the id of the block it sits under and the height it takes (card plus its
/// 12 px of air). The editor leaves that much room under the block, so later blocks move down at once
/// (design-notes 11.4).
pub(crate) fn set_inflow(v: Option<(u64, f32)>) {
    INFLOW.with(|c| c.set(v));
}

/// The in-flow note now (block id, room).
pub(crate) fn inflow() -> Option<(u64, f32)> {
    INFLOW.with(std::cell::Cell::get)
}

/// The room the in-flow note takes under block `id` (0 when it is not the anchor).
pub(crate) fn inflow_after(id: u64) -> f32 {
    INFLOW
        .with(|c| c.get())
        .filter(|(b, _)| *b == id)
        .map_or(0., |(_, h)| h)
}

thread_local! {
    static TAIL_ROOM: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
}

/// The room an overlay (the "Linked here" strip) needs under the last block, 0 when there is none. The editor
/// leaves at least this much below its last block, so the strip can be scrolled fully clear of the status bar.
pub(crate) fn set_tail_room(h: f32) {
    TAIL_ROOM.with(|c| c.set(h));
}

/// The room the overlay under the last block needs now.
pub(crate) fn tail_room() -> f32 {
    TAIL_ROOM.with(std::cell::Cell::get)
}

thread_local! {
    static LAYOUT: std::cell::Cell<u8> = const { std::cell::Cell::new(3) };
    static MARGIN_W: std::cell::Cell<f32> = const { std::cell::Cell::new(340.) };
    static BESIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SHAPE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Records the width of the margin column the editor laid out this frame (340 when the desktop
/// anatomy applies, 280 to 340 on Expanded).
pub(crate) fn set_margin_w(w: f32) {
    MARGIN_W.with(|c| c.set(w));
}

/// The margin column's width this frame: the margin cards fill exactly this, never more.
pub(crate) fn margin_w() -> f32 {
    MARGIN_W.with(std::cell::Cell::get)
}

/// Records whether a sidebar sits at the window's left edge this frame.
pub(crate) fn set_beside(on: bool) {
    BESIDE.with(|c| c.set(on));
}

/// A sidebar at the window's left edge this frame.
pub(crate) fn beside() -> bool {
    BESIDE.with(std::cell::Cell::get)
}

/// Records the margin shape the workspace chose for this frame (the editor lays its columns out
/// for it).
pub(crate) fn set_shape(shape: MarginShape) {
    SHAPE.with(|c| c.set(shape as u8));
}

/// The margin shape of the current frame.
pub(crate) fn current_shape() -> MarginShape {
    if SHAPE.with(std::cell::Cell::get) == 0 {
        MarginShape::Column
    } else {
        MarginShape::Gutter
    }
}

/// Records the layout the frame is drawn in, for code that has no `Env` at hand (the theme's
/// type metrics). Called by [`super::sync`].
pub(crate) fn set_current(layout: Layout) {
    LAYOUT.with(|c| c.set(layout as u8));
}

/// The layout of the current frame ([`Layout::Wide`] before the first frame).
pub(crate) fn current() -> Layout {
    match LAYOUT.with(std::cell::Cell::get) {
        0 => Layout::Compact,
        1 => Layout::Medium,
        2 => Layout::Expanded,
        _ => Layout::Wide,
    }
}

/// The type scale of the current frame's layout.
pub(crate) fn current_scale() -> Option<TypeScale> {
    type_scale(current())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(c: Columns, handle: f32) -> f32 {
        c.margin_x + c.margin_w - (c.text_x - handle)
    }

    #[test]
    fn phone_text_is_width_minus_64() {
        let c = columns(Layout::Compact, 390., MarginShape::Gutter).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (32., 326., 358., 32.)
        );
    }

    #[test]
    fn tablet_portrait_matches_the_mockup() {
        let c = columns(Layout::Medium, 820., MarginShape::Gutter).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (98., 628., 726., 44.)
        );
        assert_eq!(sum(c, 48.), 720.);
    }

    #[test]
    fn tablet_text_is_fluid_between_440_and_620() {
        assert_eq!(
            columns(Layout::Medium, 600., MarginShape::Gutter)
                .unwrap()
                .text_w,
            476.
        );
        assert_eq!(
            columns(Layout::Medium, 999., MarginShape::Gutter)
                .unwrap()
                .text_w,
            628.
        );
        assert!(
            columns(Layout::Medium, 500., MarginShape::Gutter)
                .unwrap()
                .text_w
                >= 400.
        );
    }

    #[test]
    fn landscape_column_matches_the_mockup() {
        let c = columns(Layout::Expanded, 1180., MarginShape::Column).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (104., 628., 768., 340.)
        );
    }

    #[test]
    fn landscape_with_the_library_pinned_centres_the_gutter() {
        let c = columns(Layout::Expanded, 900., MarginShape::Gutter).unwrap();
        assert_eq!((c.text_x, c.text_w, c.margin_w), (138., 628., 44.));
    }

    #[test]
    fn narrow_expanded_column_squeezes_margin_then_text() {
        let c = columns(Layout::Expanded, 1000., MarginShape::Column).unwrap();
        assert!(c.margin_w >= 280. && c.text_w >= 540.);
        // the floors (540 + 32 + 280) eat into the right padding, but never past 24 px of it
        assert!(c.margin_x + c.margin_w <= 1000. - 24.);
    }

    #[test]
    fn wide_has_no_override() {
        assert!(columns(Layout::Wide, 1440., MarginShape::Column).is_none());
        assert!(type_scale(Layout::Wide).is_none());
    }

    #[test]
    fn the_margin_is_a_column_only_where_there_is_room() {
        assert_eq!(margin_shape(Layout::Wide, true, false), MarginShape::Column);
        assert_eq!(
            margin_shape(Layout::Wide, false, false),
            MarginShape::Column
        );
        assert_eq!(
            margin_shape(Layout::Expanded, false, false),
            MarginShape::Column
        );
        assert_eq!(
            margin_shape(Layout::Expanded, true, false),
            MarginShape::Gutter
        );
        assert_eq!(
            margin_shape(Layout::Medium, false, false),
            MarginShape::Gutter
        );
        assert_eq!(
            margin_shape(Layout::Compact, false, false),
            MarginShape::Gutter
        );
        // the Connections panel is the margin's replacement: the gutter, so the measure holds
        assert_eq!(margin_shape(Layout::Wide, false, true), MarginShape::Gutter);
        assert_eq!(
            margin_shape(Layout::Expanded, false, true),
            MarginShape::Gutter
        );
        assert_eq!(
            margin_shape(Layout::Expanded, true, true),
            MarginShape::Gutter
        );
    }

    #[test]
    fn layout_round_trips_through_the_frame_record() {
        for l in [
            Layout::Compact,
            Layout::Medium,
            Layout::Expanded,
            Layout::Wide,
        ] {
            set_current(l);
            assert_eq!(current(), l);
        }
    }
}
