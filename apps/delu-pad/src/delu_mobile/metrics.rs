//! Per-density metrics from design-notes 11.2: the type scale, the document columns and the
//! block spacing. Pure functions of the [`Layout`], the pointer and the pane width, so the web
//! build and native Android lay the page out the same way. A pointer above the phone has no
//! type override and no column override: the desktop anatomy of section 4 stays as it is.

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

/// The type scale for a layout and a pointer (`None` keeps the theme's desktop scale, 20 px
/// prose). The phone is always its own scale; above the phone, touch gets the tablet's 19 px and
/// a pointer the desktop's, at every width (design-notes 11.12: density, not width).
///
/// ```ignore
/// assert_eq!(type_scale(Layout::Compact, true).unwrap().prose, 17.5);
/// assert_eq!(type_scale(Layout::Docked, true).unwrap().prose, 19.);
/// assert!(type_scale(Layout::Docked, false).is_none());
/// ```
pub(crate) fn type_scale(layout: Layout, touch: bool) -> Option<TypeScale> {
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
        Layout::Overlay | Layout::Docked if touch => Some(TypeScale {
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
        Layout::Overlay | Layout::Docked => None,
    }
}

/// The note header's padding above the title, below the chips row and above the chips
/// (design-notes 11.2; the mockup's `.doc` padding and `row--title`, `row--props` margins).
/// `None` when the desktop theme's own padding applies (a pointer above the phone).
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
    /// The marginalia column of the desktop (a 340 px column; 280 to 340 when the pane is tight).
    Column,
    /// One kind glyph per note beside the text; the note opens in the flow or in a sheet.
    Gutter,
}

/// The smallest pane that holds the column anatomy: 56 left pad, the 48 handle, 540 text,
/// 32 gap, 280 margin and 72 right pad. A measured fit, not a screen class.
pub(crate) const COLUMN_MIN_PANE: f32 = 56. + 48. + 540. + 32. + 280. + 72.;

/// The page's side padding with a pointer (the editor's desktop page; the left one holds the
/// block handles).
pub(crate) const PAGE_PAD: f32 = 66.;

/// The measure, the text's own width (DESIGN.md §5).
const MEASURE: f32 = 620.;

/// The gap and the margin's width in `room`, the pane less the page's padding: the margin gives
/// way first (340 to 280), then the gap (`gap_max` to 32), and only then the text (DESIGN.md §10).
pub(crate) fn column_room(room: f32, gap_max: f32) -> (f32, f32) {
    let margin = (room - MEASURE - gap_max).clamp(280., 340.);
    let gap = (room - MEASURE - margin).clamp(32., gap_max);
    (gap, margin)
}

/// The margin shape: the column when the page pane itself has the room for it, the glyph gutter
/// otherwise (design-notes 11.4: "the measure never shrinks to make room for chrome").
///
/// The Connections panel takes the margin's place beside the text (idea-visualisation spec §6.2):
/// while it is open the margin is the glyph gutter, so the 620 measure never shrinks for chrome.
/// A Wide or Full page takes the column's room too, unless the text beside the column would still
/// be wider than the theme's Default width (`wider_than`, `None` on a Default page). It depends on
/// the settings and the pane alone, never on whether there is a comment, so adding one never moves
/// the text.
/// The workspace computes this once per frame, from the frame's measured pane, panel state and
/// page width, and records it ([`set_shape`]); the editor and the top bar read that one value.
pub(crate) fn margin_shape(
    pane_w: f32,
    connections_panel: bool,
    wider_than: Option<f32>,
) -> MarginShape {
    let beside = pane_w - 2. * PAGE_PAD - crate::delu_reader::state::RESERVE;
    if !connections_panel && pane_w >= COLUMN_MIN_PANE && wider_than.is_none_or(|w| beside > w) {
        MarginShape::Column
    } else {
        MarginShape::Gutter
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

/// The columns for `layout` in a pane `pane_w` wide (design-notes 11.2). `None` when the
/// editor's own desktop page layout draws them: a docked page with the margin column and a
/// pointer, where the theme's 620 measure, 52 gap and 340 column apply.
///
/// - Compact: handle 32, text = width - 64, gutter 32.
/// - Gutter (overlay, or docked without room): the composition of handle 48, text, gap 8 and
///   gutter 44 is centred; the text is `clamp(440, width - 132, 620)`.
/// - Docked with the margin column (touch): pad 56, handle 48, text 540 to 620, gap 32 to 52,
///   margin 280 to 340.
pub(crate) fn columns(
    layout: Layout,
    pane_w: f32,
    shape: MarginShape,
    touch: bool,
) -> Option<Columns> {
    match (layout, shape) {
        (Layout::Docked, _) if !touch => None,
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
            let (gap, margin_w) = column_room(room, 44.);
            let text_w = (room - gap - margin_w).clamp(540., MEASURE);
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
    static LAYOUT: std::cell::Cell<u8> = const { std::cell::Cell::new(Layout::Docked as u8) };
    static MARGIN_W: std::cell::Cell<f32> = const { std::cell::Cell::new(340.) };
    static COLUMN_GAP: std::cell::Cell<f32> =
        const { std::cell::Cell::new(crate::delu_reader::state::COLUMN_GAP) };
    static BESIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SHAPE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static SLIDE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
    static SIDEBAR_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
    static SIDEBAR_P: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
    static SIDEBAR_MOVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PANE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
}

/// Records the page pane's width this frame (the window less the sidebar's room): the space a
/// margin drawn beside the text has, for keeping its cards inside the window during a glide.
pub(crate) fn set_pane_w(w: f32) {
    PANE.with(|c| c.set(w));
}

/// The page pane's width this frame.
pub(crate) fn pane_w() -> f32 {
    PANE.with(std::cell::Cell::get)
}

/// Records the page's x offset this frame: the sidebar's room moving, in px (motion-v2 step 3).
/// The page's layout stays at the width it had; only its paint moves.
pub(crate) fn set_slide(dx: f32) {
    SLIDE.with(|c| c.set(dx));
}

/// The page's x offset this frame, for the content that glides with the sidebar.
pub(crate) fn slide() -> f32 {
    SLIDE.with(std::cell::Cell::get)
}

/// Records the sidebar's painted width, its move's progress and whether it is moving (the chrome
/// anchored to the pane's left edge glides by the same room: the breadcrumb, the status bar's
/// left words, the toggle it hands over).
pub(crate) fn set_sidebar_move(w: f32, p: f32, moving: bool) {
    SIDEBAR_W.with(|c| c.set(w));
    SIDEBAR_P.with(|c| c.set(p));
    SIDEBAR_MOVING.with(|c| c.set(moving));
}

/// The sidebar's painted width this frame (the room the pane gives up).
pub(crate) fn sidebar_w() -> f32 {
    SIDEBAR_W.with(std::cell::Cell::get)
}

/// How far the sidebar's move has travelled, 0 to 1.
pub(crate) fn sidebar_p() -> f32 {
    SIDEBAR_P.with(std::cell::Cell::get)
}

/// The sidebar's room is moving this frame.
pub(crate) fn sidebar_moving() -> bool {
    SIDEBAR_MOVING.with(std::cell::Cell::get)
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

/// Records the space between the text and the margin column laid out this frame.
pub(crate) fn set_column_gap(w: f32) {
    COLUMN_GAP.with(|c| c.set(w));
}

/// The space between the text and the margin column this frame: the cards start this far right
/// of the text.
pub(crate) fn column_gap() -> f32 {
    COLUMN_GAP.with(std::cell::Cell::get)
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

/// The layout of the current frame ([`Layout::Docked`] before the first frame).
pub(crate) fn current() -> Layout {
    match LAYOUT.with(std::cell::Cell::get) {
        0 => Layout::Compact,
        1 => Layout::Overlay,
        _ => Layout::Docked,
    }
}

/// The type scale of the current frame's layout and pointer.
pub(crate) fn current_scale() -> Option<TypeScale> {
    type_scale(current(), super::touch_density())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(c: Columns, handle: f32) -> f32 {
        c.margin_x + c.margin_w - (c.text_x - handle)
    }

    #[test]
    fn phone_text_is_width_minus_64() {
        let c = columns(Layout::Compact, 390., MarginShape::Gutter, true).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (32., 326., 358., 32.)
        );
    }

    #[test]
    fn tablet_portrait_matches_the_mockup() {
        let c = columns(Layout::Overlay, 820., MarginShape::Gutter, true).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (98., 628., 726., 44.)
        );
        assert_eq!(sum(c, 48.), 720.);
    }

    #[test]
    fn tablet_text_is_fluid_between_440_and_620() {
        assert_eq!(
            columns(Layout::Overlay, 600., MarginShape::Gutter, true)
                .unwrap()
                .text_w,
            476.
        );
        assert_eq!(
            columns(Layout::Overlay, 999., MarginShape::Gutter, true)
                .unwrap()
                .text_w,
            628.
        );
        assert!(
            columns(Layout::Overlay, 500., MarginShape::Gutter, true)
                .unwrap()
                .text_w
                >= 400.
        );
    }

    #[test]
    fn landscape_column_matches_the_mockup() {
        let c = columns(Layout::Docked, 1180., MarginShape::Column, true).unwrap();
        assert_eq!(
            (c.text_x, c.text_w, c.margin_x, c.margin_w),
            (104., 628., 768., 340.)
        );
    }

    #[test]
    fn landscape_with_the_library_pinned_centres_the_gutter() {
        let c = columns(Layout::Docked, 900., MarginShape::Gutter, true).unwrap();
        assert_eq!((c.text_x, c.text_w, c.margin_w), (138., 628., 44.));
    }

    #[test]
    fn narrow_column_squeezes_margin_then_text() {
        let c = columns(Layout::Docked, 1028., MarginShape::Column, true).unwrap();
        assert!(c.margin_w >= 280. && c.text_w >= 540.);
        // the floors (540 + 32 + 280) eat into the right padding, but never past 24 px of it
        assert!(c.margin_x + c.margin_w <= 1028. - 24.);
    }

    #[test]
    fn a_pointer_keeps_the_desktop_page() {
        // the theme's own 620 measure, 52 gap and 340 column
        assert!(columns(Layout::Docked, 1440., MarginShape::Column, false).is_none());
        // an overlay page keeps the tablet's measured columns even with a pointer
        assert!(columns(Layout::Overlay, 1180., MarginShape::Column, false).is_some());
        // and the desktop type scale, at both docked widths
        assert!(type_scale(Layout::Docked, false).is_none());
        assert!(type_scale(Layout::Overlay, false).is_none());
        assert!(type_scale(Layout::Compact, false).is_some());
    }

    #[test]
    fn touch_keeps_the_tablet_type_at_every_width_above_the_phone() {
        assert_eq!(type_scale(Layout::Overlay, true).unwrap().prose, 19.);
        assert_eq!(type_scale(Layout::Docked, true).unwrap().prose, 19.);
        assert_eq!(type_scale(Layout::Compact, true).unwrap().prose, 17.5);
    }

    #[test]
    fn wide_and_full_keep_the_column_only_where_the_text_stays_wider_than_default() {
        // a 1280 window less the sidebar: Default keeps the column, Wide and Full take its room
        assert_eq!(margin_shape(1032., false, None), MarginShape::Column);
        assert_eq!(margin_shape(1032., false, Some(620.)), MarginShape::Gutter);
        // beside the column the text would be exactly the Default width: nothing gained
        assert_eq!(margin_shape(1144., false, Some(620.)), MarginShape::Gutter);
        assert_eq!(margin_shape(1145., false, Some(620.)), MarginShape::Column);
        // a theme whose Default page is wider needs a wider window for both
        assert_eq!(margin_shape(1192., false, Some(820.)), MarginShape::Gutter);
        assert_eq!(margin_shape(1345., false, Some(820.)), MarginShape::Column);
    }

    #[test]
    fn the_margin_then_the_gap_give_way_before_the_text() {
        let text = |pane: f32| {
            let room = pane - 2. * PAGE_PAD;
            let (gap, margin) = column_room(room, 52.);
            (room - gap - margin, gap, margin)
        };
        assert_eq!(text(1192.), (668., 52., 340.));
        assert_eq!(text(1104.), (620., 52., 300.));
        assert_eq!(text(1032.), (588., 32., 280.));
        assert_eq!(text(COLUMN_MIN_PANE), (584., 32., 280.));
    }

    #[test]
    fn the_margin_is_a_column_only_where_the_pane_has_the_room() {
        assert_eq!(
            margin_shape(COLUMN_MIN_PANE, false, None),
            MarginShape::Column
        );
        assert_eq!(
            margin_shape(COLUMN_MIN_PANE - 0.1, false, None),
            MarginShape::Gutter
        );
        assert_eq!(margin_shape(1440., false, None), MarginShape::Column);
        assert_eq!(margin_shape(1000., false, None), MarginShape::Gutter);
        // the Connections panel is the margin's replacement: the gutter, so the measure holds
        assert_eq!(margin_shape(1440., true, None), MarginShape::Gutter);
        assert_eq!(
            margin_shape(COLUMN_MIN_PANE, true, None),
            MarginShape::Gutter
        );
    }

    #[test]
    fn layout_round_trips_through_the_frame_record() {
        for l in [Layout::Compact, Layout::Overlay, Layout::Docked] {
            set_current(l);
            assert_eq!(current(), l);
        }
    }
}
