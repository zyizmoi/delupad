//! How a canvas's observed size becomes GPUI's logical size and the backing-store size.
//!
//! GPUI's logical size is the canvas's CSS size and its scale factor is `devicePixelRatio`, so
//! `physical = logical * dpr`. The device-pixel box of a ResizeObserver entry gives the exact
//! physical size (it snaps at fractional zoom), but it is only trustworthy while it agrees with the
//! CSS box and the live ratio. Orca's phone emulation (and a ratio that changes without a new
//! layout) reports the 1x device box next to a ratio of 2 or 3: dividing that by the ratio makes the
//! whole UI 2 to 3 times too big and clipped. `surface_size` falls back to the CSS box then.

/// The canvas size GPUI works with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurfaceSize {
    /// Backing-store width in device pixels.
    pub physical_width: u32,
    /// Backing-store height in device pixels.
    pub physical_height: u32,
    /// Window width in logical pixels (CSS pixels).
    pub logical_width: f32,
    /// Window height in logical pixels (CSS pixels).
    pub logical_height: f32,
}

/// Half a device pixel of slack: the browser rounds the device box to whole pixels.
fn agrees(device: u32, css: f64, dpr: f64) -> bool {
    (f64::from(device) - css * dpr).abs() <= 1.0
}

/// Combines the CSS content box, the optional device-pixel box and the live `devicePixelRatio`.
///
/// `device` is `None` where the browser has no device-pixel box (Safari). A non-positive or
/// non-finite ratio counts as 1.
pub(crate) fn surface_size(css: (f64, f64), device: Option<(u32, u32)>, dpr: f64) -> SurfaceSize {
    let dpr = if dpr.is_finite() && dpr > 0.0 { dpr } else { 1.0 };
    match device {
        Some((pw, ph)) if agrees(pw, css.0, dpr) && agrees(ph, css.1, dpr) => SurfaceSize {
            physical_width: pw,
            physical_height: ph,
            logical_width: (f64::from(pw) / dpr) as f32,
            logical_height: (f64::from(ph) / dpr) as f32,
        },
        _ => SurfaceSize {
            physical_width: (css.0 * dpr).round() as u32,
            physical_height: (css.1 * dpr).round() as u32,
            logical_width: css.0 as f32,
            logical_height: css.1 as f32,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phone, tablet, desktop and the boundaries of the app's size classes.
    const WIDTHS: [f64; 12] = [
        320.0, 360.0, 375.0, 390.0, 430.0, 599.0, 600.0, 820.0, 999.0, 1000.0, 1323.0, 1324.0,
    ];

    #[test]
    fn a_consistent_device_box_is_kept_exactly() {
        for dpr in [1.0, 2.0, 3.0] {
            for w in WIDTHS {
                let (pw, ph) = ((w * dpr) as u32, (667.0 * dpr) as u32);
                let s = surface_size((w, 667.0), Some((pw, ph)), dpr);
                assert_eq!((s.physical_width, s.physical_height), (pw, ph));
                assert_eq!(s.logical_width, w as f32, "w {w} dpr {dpr}");
                assert_eq!(s.logical_height, 667.0);
            }
        }
    }

    #[test]
    fn a_stale_one_x_device_box_does_not_inflate_the_ui() {
        // The Orca emulation case: 375 device px next to dpr 3.
        for dpr in [2.0, 3.0] {
            for w in WIDTHS {
                let s = surface_size((w, 667.0), Some((w as u32, 667)), dpr);
                assert_eq!(s.logical_width, w as f32, "w {w} dpr {dpr}");
                assert_eq!(s.physical_width, (w * dpr).round() as u32);
                assert_eq!(s.physical_height, (667.0 * dpr).round() as u32);
            }
        }
    }

    #[test]
    fn without_a_device_box_the_css_box_rules() {
        for dpr in [1.0, 2.0, 3.0, 1.25] {
            for w in WIDTHS {
                let s = surface_size((w, 844.0), None, dpr);
                assert_eq!(s.logical_width, w as f32);
                assert_eq!(s.physical_width, (w * dpr).round() as u32);
            }
        }
    }

    #[test]
    fn fractional_zoom_keeps_the_snapped_device_box() {
        let s = surface_size((800.0, 600.0), Some((1000, 750)), 1.25);
        assert_eq!((s.physical_width, s.physical_height), (1000, 750));
        assert_eq!(s.logical_width, 800.0);
    }

    #[test]
    fn a_bad_ratio_counts_as_one() {
        for dpr in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            let s = surface_size((390.0, 844.0), None, dpr);
            assert_eq!((s.physical_width, s.logical_width), (390, 390.0));
        }
    }
}
