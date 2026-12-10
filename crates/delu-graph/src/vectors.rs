//! Small int8 vector table shared by the similarity and same-question steps.

/// Unit vectors stored as one int8 row each plus a scale. A row that could not be made (empty
/// text) is all zeros with scale 0, so row numbers always line up with the caller's own list.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Int8Matrix {
    dim: usize,
    rows: Vec<i8>,
    scales: Vec<f32>,
}

pub(crate) fn norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

pub(crate) fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Scales `v` to unit length; false (and untouched) if it is zero or not finite.
pub(crate) fn unit(v: &mut [f32]) -> bool {
    let n = norm(v);
    if n > 0.0 && n.is_finite() {
        for x in v.iter_mut() {
            *x /= n;
        }
        true
    } else {
        false
    }
}

/// Quantises a unit vector to int8 and its scale.
pub(crate) fn quantise(v: &[f32]) -> (Vec<i8>, f32) {
    let peak = v.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    if peak <= 0.0 || !peak.is_finite() {
        return (vec![0; v.len()], 0.0);
    }
    let scale = peak / 127.0;
    #[allow(clippy::cast_possible_truncation)]
    // Reason: |x / scale| <= 127 by construction, so the cast cannot overflow.
    let row = v.iter().map(|x| (x / scale).round() as i8).collect();
    (row, scale)
}

/// Quantises a vector to int16 and a scale that is a power of two. The note vectors are kept this way in the cache:
/// int8 loses what the centring (which takes the shared direction out) leaves of them. A power of two as the
/// scale makes the round trip exact: the quantised vector gives the same scale and the same numbers again.
pub(crate) fn quantise16(v: &[f32]) -> (Vec<i16>, f32) {
    let peak = v.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    if peak <= 0.0 || !peak.is_finite() {
        return (vec![0; v.len()], 0.0);
    }
    let mut scale = 1.0_f32;
    // the smallest power of two with peak / scale <= 32767
    while peak / scale > f32::from(i16::MAX) {
        scale *= 2.0;
    }
    while peak / scale <= f32::from(i16::MAX) / 2.0 && scale > f32::MIN_POSITIVE * 4.0 {
        scale /= 2.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    // Reason: |x / scale| <= 32767 by construction, so the cast cannot overflow.
    let row = v.iter().map(|x| (x / scale).round() as i16).collect();
    (row, scale)
}

/// The vector as the cache gives it back: quantised and scaled up again. A note's vector is made this way when it is
/// embedded, so what is built from a first read and what is built from the cache are the same numbers.
pub(crate) fn as_cached(v: &[f32]) -> Vec<f32> {
    let (row, scale) = quantise16(v);
    row.iter().map(|x| f32::from(*x) * scale).collect()
}

pub(crate) fn dot_i8(a: &[i8], b: &[i8]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| i32::from(*x) * i32::from(*y))
        .sum()
}

impl Int8Matrix {
    pub(crate) fn new(dim: usize) -> Self {
        Self {
            dim,
            rows: Vec::new(),
            scales: Vec::new(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.scales.len()
    }

    /// Appends a row: `v` normalised, or zeros if it has the wrong size or no direction.
    /// Returns whether a real vector was stored.
    pub(crate) fn push(&mut self, v: &[f32]) -> bool {
        let mut u = v.to_vec();
        if v.len() == self.dim && unit(&mut u) {
            let (row, scale) = quantise(&u);
            self.rows.extend_from_slice(&row);
            self.scales.push(scale);
            true
        } else {
            self.rows.extend(std::iter::repeat_n(0, self.dim));
            self.scales.push(0.0);
            false
        }
    }

    /// Appends an already quantised row.
    pub(crate) fn push_raw(&mut self, row: &[i8], scale: f32) {
        if row.len() == self.dim {
            self.rows.extend_from_slice(row);
            self.scales.push(scale);
        } else {
            self.rows.extend(std::iter::repeat_n(0, self.dim));
            self.scales.push(0.0);
        }
    }

    /// Replaces row `i` with `v` normalised, or with zeros if it has the wrong size or no
    /// direction. Returns whether a real vector was stored (false too when `i` is out of range).
    pub(crate) fn set(&mut self, i: usize, v: &[f32]) -> bool {
        if i >= self.scales.len() {
            return false;
        }
        let mut u = v.to_vec();
        let real = v.len() == self.dim && unit(&mut u);
        let (row, scale) = if real {
            quantise(&u)
        } else {
            (vec![0; self.dim], 0.0)
        };
        let start = i * self.dim;
        if let Some(dst) = self.rows.get_mut(start..start + self.dim) {
            dst.copy_from_slice(&row);
        }
        if let Some(s) = self.scales.get_mut(i) {
            *s = scale;
        }
        real && scale > 0.0
    }

    /// The integer dot product of row `i` with every row (0 for rows without a vector), for one
    /// scan that serves both the row's own neighbours and the lists it may enter.
    pub(crate) fn dots(&self, i: usize) -> Vec<i32> {
        let row = self.row(i);
        (0..self.len())
            .map(|j| {
                if j == i || !self.has(j) {
                    0
                } else {
                    dot_i8(row, self.row(j))
                }
            })
            .collect()
    }

    /// The score `owner` gives `other` from their integer dot, in the same order of operations
    /// `top_k` uses, so a list patched by hand is bit-identical to one scanned from scratch.
    pub(crate) fn score_of(&self, owner: usize, other: usize, dot: i32) -> f32 {
        dot as f32 * self.scale(owner) * self.scale(other)
    }

    pub(crate) fn has(&self, i: usize) -> bool {
        self.scales.get(i).is_some_and(|s| *s > 0.0)
    }

    pub(crate) fn row(&self, i: usize) -> &[i8] {
        let start = i * self.dim;
        self.rows.get(start..start + self.dim).unwrap_or(&[])
    }

    pub(crate) fn scale(&self, i: usize) -> f32 {
        self.scales.get(i).copied().unwrap_or(0.0)
    }

    /// Cosine of rows `i` and `j` (0 if either is missing).
    pub(crate) fn cos(&self, i: usize, j: usize) -> f32 {
        let (a, b) = (self.row(i), self.row(j));
        if a.len() != b.len() {
            return 0.0;
        }
        dot_i8(a, b) as f32 * self.scale(i) * self.scale(j)
    }

    /// The `k` best rows for row `i`, best first, skipping `i` and rows without a vector.
    pub(crate) fn top_k(&self, i: usize, k: usize) -> Vec<(u32, f32)> {
        let mut best: Vec<(u32, f32)> = Vec::with_capacity(k + 1);
        if k == 0 || !self.has(i) {
            return best;
        }
        let (row, si) = (self.row(i), self.scale(i));
        let mut floor = f32::NEG_INFINITY;
        for j in 0..self.len() {
            if j == i || !self.has(j) {
                continue;
            }
            let c = dot_i8(row, self.row(j)) as f32 * si * self.scale(j);
            if best.len() < k || c > floor {
                let at = best.partition_point(|(_, s)| *s >= c);
                best.insert(at, (u32::try_from(j).unwrap_or(u32::MAX), c));
                best.truncate(k);
                if best.len() == k {
                    floor = best.last().map_or(f32::NEG_INFINITY, |(_, s)| *s);
                }
            }
        }
        best
    }

    /// Like [`top_k`](Self::top_k) but only rows for which `keep` is true.
    pub(crate) fn top_k_where(
        &self,
        i: usize,
        k: usize,
        keep: impl Fn(usize) -> bool,
    ) -> Vec<(u32, f32)> {
        let mut best: Vec<(u32, f32)> = Vec::with_capacity(k + 1);
        if k == 0 || !self.has(i) {
            return best;
        }
        let (row, si) = (self.row(i), self.scale(i));
        for j in 0..self.len() {
            if j == i || !self.has(j) || !keep(j) {
                continue;
            }
            let c = dot_i8(row, self.row(j)) as f32 * si * self.scale(j);
            let at = best.partition_point(|(_, s)| *s >= c);
            if at < k {
                best.insert(at, (u32::try_from(j).unwrap_or(u32::MAX), c));
                best.truncate(k);
            }
        }
        best
    }

    /// Like [`top_k_where`](Self::top_k_where) but scored against an external quantised
    /// query row (built with [`quantise`]) instead of a stored row: the query row's scale
    /// plays the owner's. A query row of the wrong length, a zero or non-finite scale, or
    /// `k == 0` matches nothing. Rows without a vector (scale 0) never match.
    pub(crate) fn top_k_query(
        &self,
        q_row: &[i8],
        q_scale: f32,
        k: usize,
        keep: impl Fn(usize) -> bool,
    ) -> Vec<(u32, f32)> {
        let mut best: Vec<(u32, f32)> = Vec::with_capacity(k.min(self.len()).saturating_add(1));
        if k == 0 || q_row.len() != self.dim || q_scale <= 0.0 || !q_scale.is_finite() {
            return best;
        }
        for j in 0..self.len() {
            if !self.has(j) || !keep(j) {
                continue;
            }
            let c = dot_i8(q_row, self.row(j)) as f32 * q_scale * self.scale(j);
            let at = best.partition_point(|(_, s)| *s >= c);
            if at < k {
                best.insert(at, (u32::try_from(j).unwrap_or(u32::MAX), c));
                best.truncate(k);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_k_orders_and_skips_self_and_empty_rows() {
        let mut m = Int8Matrix::new(2);
        assert!(m.push(&[1.0, 0.0]));
        assert!(m.push(&[0.9, 0.1]));
        assert!(!m.push(&[0.0, 0.0]));
        assert!(m.push(&[0.0, 1.0]));
        let top = m.top_k(0, 5);
        assert_eq!(top.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [1, 3]);
        assert!(top[0].1 > 0.98 && top[1].1.abs() < 0.02);
        assert!(m.top_k(2, 3).is_empty(), "a zero row has no neighbours");
        assert!((m.cos(0, 1) - 0.994).abs() < 0.01);
    }

    #[test]
    fn top_k_query_ranks_an_external_row_and_honours_keep() {
        let mut m = Int8Matrix::new(2);
        assert!(m.push(&[1.0, 0.0]));
        assert!(m.push(&[0.9, 0.1]));
        assert!(!m.push(&[0.0, 0.0]));
        assert!(m.push(&[0.0, 1.0]));
        let (q, scale) = quantise(&[1.0, 0.0]);
        let top = m.top_k_query(&q, scale, 5, |_| true);
        assert_eq!(top.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [0, 1, 3]);
        assert!(top[0].1 > 0.99 && top[1].1 > 0.98);
        let kept = m.top_k_query(&q, scale, 5, |j| j != 0);
        assert_eq!(kept.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [1, 3]);
        assert!(
            m.top_k_query(&q, scale, 0, |_| true).is_empty(),
            "k == 0 matches nothing"
        );
        assert!(
            m.top_k_query(&q, 0.0, 5, |_| true).is_empty(),
            "a zero-scale query matches nothing"
        );
        let (wide, wide_scale) = quantise(&[1.0, 0.0, 0.0]);
        assert!(
            m.top_k_query(&wide, wide_scale, 5, |_| true).is_empty(),
            "a query row of the wrong length matches nothing"
        );
    }
}
