//! The path of a line on the lines page, in px of the pane, and what is asked of a path: how long
//! it is, where along it a sign stands, how near a pointer is.

/// A point.
pub(crate) type P = [f32; 2];

/// Where a line leaves or meets a note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tip {
    /// The end of the words or of the title.
    pub(crate) at: P,
    /// The note's edge on that side.
    pub(crate) edge: f32,
    /// It leaves to the right.
    pub(crate) right: bool,
}

/// How round a corner is.
pub(crate) const BEND: f32 = 8.;

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// From the words to the note's edge, across the gap in one curve, and on to the other words.
pub(crate) fn across(a: Tip, b: Tip) -> Vec<P> {
    let (ay, by) = (a.at[1], b.at[1]);
    let steps = ((by - ay).abs() / 14.).clamp(22., 140.).round();
    let reach = ((b.edge - a.edge).abs() * 0.58).max(24.) * (b.edge - a.edge).signum();
    let mut out = vec![a.at];
    for i in 0..=steps as usize {
        let t = i as f32 / steps;
        let m = 1. - t;
        let (p0, p1, p2, p3) = (m * m * m, 3. * m * m * t, 3. * m * t * t, t * t * t);
        out.push([
            p0 * a.edge + p1 * (a.edge + reach) + p2 * (b.edge - reach) + p3 * b.edge,
            (p0 + p1) * ay + (p2 + p3) * by,
        ]);
    }
    out.push(b.at);
    out
}

/// A quarter turn that ends at `to`, round the corner at `corner`.
fn turn(out: &mut Vec<P>, corner: P, to: P) {
    let Some(&from) = out.last() else { return };
    for i in 1..=5 {
        let t = i as f32 / 5.;
        out.push([
            lerp(lerp(from[0], corner[0], t), lerp(corner[0], to[0], t), t),
            lerp(lerp(from[1], corner[1], t), lerp(corner[1], to[1], t), t),
        ]);
    }
}

/// Along `a`'s height to `x`, straight up or down, then to `b`: many lines share the upright.
pub(crate) fn upright(a: P, b: P, x: f32) -> Vec<P> {
    let down = (b[1] - a[1]).signum();
    let bend = BEND.min((b[1] - a[1]).abs() / 2.);
    let (from, to) = ((a[0] - x).signum(), (b[0] - x).signum());
    let mut out = vec![a, [x + from * bend, a[1]]];
    if bend > 0.5 {
        turn(&mut out, [x, a[1]], [x, a[1] + down * bend]);
        out.push([x, b[1] - down * bend]);
        turn(&mut out, [x, b[1]], [x + to * bend, b[1]]);
    }
    out.push(b);
    out
}

fn step(a: P, b: P) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

pub(crate) fn length(path: &[P]) -> f32 {
    path.windows(2).map(|w| step(w[0], w[1])).sum()
}

/// The point `along` px down the path; its end when it is shorter.
pub(crate) fn point_at(path: &[P], mut along: f32) -> Option<P> {
    for w in path.windows(2) {
        let l = step(w[0], w[1]);
        if along <= l && l > 0. {
            let t = along / l;
            return Some([lerp(w[0][0], w[1][0], t), lerp(w[0][1], w[1][1], t)]);
        }
        along -= l;
    }
    path.last().copied()
}

/// The first `along` px of the path.
pub(crate) fn cut(path: &[P], mut along: f32) -> Vec<P> {
    let mut out: Vec<P> = path.first().copied().into_iter().collect();
    for w in path.windows(2) {
        let l = step(w[0], w[1]);
        if along < l {
            let t = along / l;
            out.push([lerp(w[0][0], w[1][0], t), lerp(w[0][1], w[1][1], t)]);
            break;
        }
        along -= l;
        out.push(w[1]);
    }
    out
}

/// How far `p` is from the path.
pub(crate) fn distance(path: &[P], p: P) -> f32 {
    path.windows(2)
        .map(|w| {
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let l = dx * dx + dy * dy;
            let t = if l > 0. {
                (((p[0] - w[0][0]) * dx + (p[1] - w[0][1]) * dy) / l).clamp(0., 1.)
            } else {
                0.
            };
            step(p, [w[0][0] + dx * t, w[0][1] + dy * t])
        })
        .fold(f32::INFINITY, f32::min)
}

/// The path moved `by` px to its side, for a double line.
pub(crate) fn beside(path: &[P], by: f32) -> Vec<P> {
    (0..path.len())
        .map(|i| {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(path.len() - 1)]);
            let l = step(a, b).max(0.001);
            [
                path[i][0] - (b[1] - a[1]) / l * by,
                path[i][1] + (b[0] - a[0]) / l * by,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip(x: f32, y: f32, edge: f32, right: bool) -> Tip {
        Tip {
            at: [x, y],
            edge,
            right,
        }
    }

    #[test]
    fn a_line_goes_from_the_words_to_the_words_and_never_back() {
        let path = across(tip(180., 40., 200., true), tip(320., 400., 300., false));
        assert_eq!(path.first(), Some(&[180., 40.]));
        assert_eq!(path.last(), Some(&[320., 400.]));
        assert!(
            path.windows(2)
                .all(|w| w[1][0] >= w[0][0] - 0.01 && w[1][1] >= w[0][1] - 0.01)
        );
    }

    #[test]
    fn an_upright_runs_at_its_x_up_or_down_and_when_the_ends_are_level() {
        for by in [300., -300., 6., 0.] {
            let path = upright([200., 50.], [260., 50. + by], 220.);
            assert_eq!(path.first(), Some(&[200., 50.]));
            assert_eq!(path.last(), Some(&[260., 50. + by]));
            assert!(path.iter().flatten().all(|v| v.is_finite()));
        }
        let path = upright([200., 50.], [260., 350.], 220.);
        assert!(distance(&path, [220., 200.]) < 0.01);
    }

    #[test]
    fn a_place_along_a_path_and_the_distance_to_it() {
        let path = [[0., 0.], [10., 0.], [10., 10.]];
        assert_eq!(length(&path), 20.);
        assert_eq!(point_at(&path, 15.), Some([10., 5.]));
        assert_eq!(point_at(&path, 99.), Some([10., 10.]));
        assert_eq!(point_at(&[], 1.), None);
        assert_eq!(cut(&path, 15.), [[0., 0.], [10., 0.], [10., 5.]]);
        assert_eq!(cut(&path, 99.), path);
        assert_eq!(cut(&path, 0.), [[0., 0.], [0., 0.]]);
        assert_eq!(distance(&path, [5., 3.]), 3.);
        assert_eq!(beside(&path[..2], 2.), [[0., 2.], [10., 2.]]);
    }
}
