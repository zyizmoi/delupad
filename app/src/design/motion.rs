//! Motion (design/design-notes.md section 6): two durations and two curves, nothing else.
//! 90 ms for a press or a hover colour, 160 ms for a menu, a note, a sheet or a switch. Ease-out
//! on the way in, ease-in on the way out; no spring, no overshoot.

use std::time::Duration;

/// A press or a hover colour (`--dur-micro`).
pub const MICRO: Duration = Duration::from_millis(90);
/// A palette, menu, note, sheet or switch (`--dur-short`).
pub const SHORT: Duration = Duration::from_millis(160);
/// `--dur-short` in milliseconds.
pub const SHORT_MS: i64 = 160;

/// `--ease-out`: `cubic-bezier(0.16, 1, 0.3, 1)`, for things that arrive.
pub fn ease_out(t: f32) -> f32 {
    bezier(0.16, 1., 0.3, 1., t)
}
/// `--ease-in`: `cubic-bezier(0.7, 0, 0.84, 0)`, for things that leave.
pub fn ease_in(t: f32) -> f32 {
    bezier(0.7, 0., 0.84, 0., t)
}

/// The CSS `cubic-bezier(x1, y1, x2, y2)` curve at progress `t` (0 to 1): the y of the curve where its x is `t`.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    if t == 0. || t == 1. {
        return t;
    }
    let at = |a: f32, b: f32, s: f32| {
        3. * a * (1. - s).powi(2) * s + 3. * b * (1. - s) * s * s + s.powi(3)
    };
    // x(s) rises with s, so bisection finds the s whose x is t
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if at(x1, x2, mid) < t {
            lo = mid
        } else {
            hi = mid
        }
    }
    at(y1, y2, (lo + hi) / 2.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_0_and_end_at_1() {
        for f in [ease_out, ease_in] {
            assert!(f(0.).abs() < 1e-3);
            assert!((f(1.) - 1.).abs() < 1e-3);
        }
    }

    #[test]
    fn ease_out_is_quick_first_and_ease_in_slow_first() {
        assert!(ease_out(0.2) > 0.5);
        assert!(ease_in(0.2) < 0.1);
        assert!(ease_out(0.5) > ease_in(0.5));
    }

    #[test]
    fn curves_never_overshoot() {
        for i in 0..=20 {
            let t = i as f32 / 20.;
            assert!(
                (0. ..=1.001).contains(&ease_out(t)) && (0. ..=1.001).contains(&ease_in(t)),
                "{t}"
            );
        }
    }
}
