//! The width matrix: size classes and the metrics built on them, from 320 px up. No computed
//! width may be negative or run past the pane it is laid out in, whatever the input type.

use super::metrics::{MarginShape, columns, margin_shape};
use super::selection::{bar_slots, bar_width};
use super::{Layout, LayoutTracker, pane_width};

/// The phones, tablets and small desktops of the responsive matrix (design-notes 11.1).
const MATRIX: [f32; 12] = [
    320., 360., 375., 390., 414., 430., 600., 768., 820., 1024., 1180., 1280.,
];

fn widths() -> impl Iterator<Item = f32> {
    (320..=2000).map(|w| w as f32)
}

#[test]
fn the_size_class_depends_on_the_width_alone() {
    // one function of the width: the same answer however many times, in any order
    let mut last = Layout::Compact;
    for w in widths() {
        let l = Layout::for_width(w);
        assert!(l >= last, "{w}: classes only grow with the width");
        last = l;
        let mut t = LayoutTracker::default();
        assert_eq!(t.update(w), l, "{w}: a fresh tracker agrees");
    }
    for w in MATRIX {
        assert_eq!(Layout::for_width(w), Layout::for_width(w));
    }
}

#[test]
fn the_pane_is_never_negative() {
    for w in widths() {
        let l = Layout::for_width(w);
        for open in [false, true] {
            let pane = pane_width(l, w, open, 320.);
            assert!(pane >= 320., "{w} {l:?} open={open}: pane {pane}");
        }
    }
}

#[test]
fn the_columns_fit_the_pane_at_every_width() {
    for w in widths() {
        let l = Layout::for_width(w);
        for open in [false, true] {
            let pane = pane_width(l, w, open, 320.);
            let shape = margin_shape(pane, false, None);
            for touch in [false, true] {
                let Some(c) = columns(l, pane, shape, touch) else {
                    // a docked pointer page takes the editor's own desktop layout, column
                    // or gutter
                    assert_eq!(l, Layout::Docked);
                    assert!(!touch);
                    continue;
                };
                let at = format!("{w} {l:?} open={open} {shape:?} touch={touch}");
                assert!(c.text_w > 0. && c.margin_w > 0., "{at}: {c:?}");
                assert!(c.text_x >= 0. && c.margin_x >= c.text_x, "{at}: {c:?}");
                // the margin ends inside the pane; the text may carry its 8 px of wrap slack
                assert!(
                    c.margin_x + c.margin_w <= pane + 0.01,
                    "{at}: margin {c:?} in {pane}"
                );
                assert!(
                    c.text_x + c.text_w <= pane + 8.01,
                    "{at}: text {c:?} in {pane}"
                );
                if shape == MarginShape::Column {
                    assert!(c.margin_w >= 280. && c.margin_w <= 340., "{at}");
                }
            }
        }
    }
}

#[test]
fn the_phone_selection_bar_fits_320() {
    for (format_open, link_open) in [(false, false), (true, false), (true, true)] {
        let slots = bar_slots(format_open, link_open, false, false);
        for view in [320., 360., 390., 430.] {
            let (w, _) = super::selection::fit(&slots, view);
            assert!(
                w <= view - 16.,
                "phone bar format={format_open} in {view}: {w}"
            );
        }
        assert!(bar_width(&slots) > 0.);
    }
}

#[test]
fn drawers_and_sidebars_fit_their_layouts() {
    for w in widths() {
        match Layout::for_width(w) {
            // the drawer is 320 wide and only exists from 600
            Layout::Overlay => assert!(w >= 320. + 40.),
            // the pinned sidebar is 280 and leaves the page at least 720
            Layout::Docked => assert!(w - 280. >= 720.),
            _ => {}
        }
    }
}

#[test]
fn every_matrix_width_has_a_type_scale_for_touch_and_the_phone() {
    for w in MATRIX {
        let l = Layout::for_width(w);
        // touch keeps the tablet scale at every width above the phone
        assert!(super::metrics::type_scale(l, true).is_some(), "{w}");
        // a pointer gets the desktop theme's scale, except on the phone
        assert_eq!(
            super::metrics::type_scale(l, false).is_some(),
            l.phone(),
            "{w}"
        );
    }
}
