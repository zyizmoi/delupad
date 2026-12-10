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
    let mut row = Vec::new();
    let scale = quantise_into(v, &mut row);
    (row, scale)
}

/// [`quantise`] into a reused buffer (capacity kept): the live query's
/// quantised row is built this way so a repeat query allocates nothing.
pub(crate) fn quantise_into(v: &[f32], out: &mut Vec<i8>) -> f32 {
    let peak = v.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    out.clear();
    if peak <= 0.0 || !peak.is_finite() {
        out.resize(v.len(), 0);
        return 0.0;
    }
    let scale = peak / 127.0;
    #[allow(clippy::cast_possible_truncation)]
    // Reason: |x / scale| <= 127 by construction, so the cast cannot overflow.
    out.extend(v.iter().map(|x| (x / scale).round() as i8));
    scale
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

/// Integer dot product over the common length. The plain iterator sum is
/// deliberate: rustc 1.100.1 emits `sdot.4s`/`sdot.2s` (NEON widening
/// products) for this loop on aarch64, and `i32x4.extmul_low_i16x8_s`
/// SIMD128 when wasm32 is built with `+simd128` (without that target feature
/// wasm stays scalar). Hand-blocked scalar partial sums were 5x slower on
/// this code's bench. Integer addition is exact in any order, so the total
/// is identical to a sequential sum however the compiler groups it.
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

    /// One scan behind every top-k: rows are walked as contiguous chunks
    /// (no per-row slice bounds checks), scores below `min_score` are pruned
    /// before the insert search, and once `out` holds `k` rows a candidate
    /// must beat the current worst score to cost anything beyond one
    /// comparison. `out` is cleared and refilled best first (ties to the
    /// lower row), so its capacity survives across queries. A zero or
    /// non-finite query scale, a wrong-length query row, `dim == 0` or
    /// `k == 0` match nothing.
    fn scan_top_k(
        &self,
        q_row: &[i8],
        q_scale: f32,
        k: usize,
        min_score: f32,
        keep: impl Fn(usize) -> bool,
        out: &mut Vec<(u32, f32)>,
    ) {
        out.clear();
        if k == 0
            || self.dim == 0
            || q_row.len() != self.dim
            || q_scale <= 0.0
            || !q_scale.is_finite()
        {
            return;
        }
        out.reserve(k.min(self.len()));
        let mut floor = f32::NEG_INFINITY;
        for (j, (row, scale)) in self
            .rows
            .chunks_exact(self.dim)
            .zip(&self.scales)
            .enumerate()
        {
            if scale.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || !keep(j) {
                continue;
            }
            let c = dot_i8(q_row, row) as f32 * q_scale * *scale;
            if c < min_score || (out.len() >= k && c <= floor) {
                continue;
            }
            let at = out.partition_point(|(_, s)| *s >= c);
            out.insert(at, (u32::try_from(j).unwrap_or(u32::MAX), c));
            out.truncate(k);
            if out.len() == k {
                floor = out.last().map_or(f32::NEG_INFINITY, |(_, s)| *s);
            }
        }
    }

    /// The `k` best rows for row `i`, best first, skipping `i` and rows without a vector.
    pub(crate) fn top_k(&self, i: usize, k: usize) -> Vec<(u32, f32)> {
        let mut best = Vec::new();
        if k == 0 || !self.has(i) {
            return best;
        }
        let (row, si) = (self.row(i), self.scale(i));
        self.scan_top_k(row, si, k, f32::NEG_INFINITY, |j| j != i, &mut best);
        best
    }

    /// Like [`top_k`](Self::top_k) but only rows for which `keep` is true.
    pub(crate) fn top_k_where(
        &self,
        i: usize,
        k: usize,
        keep: impl Fn(usize) -> bool,
    ) -> Vec<(u32, f32)> {
        let mut best = Vec::new();
        if k == 0 || !self.has(i) {
            return best;
        }
        let (row, si) = (self.row(i), self.scale(i));
        self.scan_top_k(
            row,
            si,
            k,
            f32::NEG_INFINITY,
            |j| j != i && keep(j),
            &mut best,
        );
        best
    }

    /// Like [`top_k_where`](Self::top_k_where) but scored against an external quantised
    /// query row (built with [`quantise`]) instead of a stored row: the query row's scale
    /// plays the owner's. A query row of the wrong length, a zero or non-finite scale, or
    /// `k == 0` matches nothing. Rows without a vector (scale 0) never match. Test-only:
    /// production queries go through [`top_k_query_owned_into`](Self::top_k_query_owned_into).
    #[cfg(test)]
    pub(crate) fn top_k_query(
        &self,
        q_row: &[i8],
        q_scale: f32,
        k: usize,
        keep: impl Fn(usize) -> bool,
    ) -> Vec<(u32, f32)> {
        let mut best = Vec::new();
        self.top_k_query_into(q_row, q_scale, k, keep, &mut best);
        best
    }

    /// [`top_k_query`](Self::top_k_query) into a reused buffer: `out` is
    /// cleared and keeps its capacity across calls.
    #[cfg(test)]
    pub(crate) fn top_k_query_into(
        &self,
        q_row: &[i8],
        q_scale: f32,
        k: usize,
        keep: impl Fn(usize) -> bool,
        out: &mut Vec<(u32, f32)>,
    ) {
        self.scan_top_k(q_row, q_scale, k, f32::NEG_INFINITY, keep, out);
    }

    /// The external-query scan with the cosine floor applied inside it: the
    /// live query's path, which also skips rows whose `owners` entry is
    /// [`u32::MAX`] (orphaned by a replacement) or whose owner is `excluded`.
    #[allow(
        clippy::too_many_arguments,
        reason = "the scan's scalars travel together from its one call site"
    )]
    pub(crate) fn top_k_query_owned_into(
        &self,
        q_row: &[i8],
        q_scale: f32,
        k: usize,
        owners: &[u32],
        excluded: Option<usize>,
        min_score: f32,
        out: &mut Vec<(u32, f32)>,
    ) {
        self.scan_top_k(
            q_row,
            q_scale,
            k,
            min_score,
            |j| {
                owners
                    .get(j)
                    .is_some_and(|o| *o != u32::MAX && excluded != Some(*o as usize))
            },
            out,
        );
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

    #[test]
    fn dot_i8_matches_the_sequential_sum_at_every_length() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as i8
        };
        for n in [
            0_usize, 1, 2, 3, 4, 5, 31, 32, 33, 63, 64, 65, 256, 384, 511,
        ] {
            let a: Vec<i8> = (0..n).map(|_| next()).collect();
            let b: Vec<i8> = (0..n).map(|_| next()).collect();
            let naive: i32 = a
                .iter()
                .zip(&b)
                .map(|(x, y)| i32::from(*x) * i32::from(*y))
                .sum();
            assert_eq!(dot_i8(&a, &b), naive, "length {n}");
            assert_eq!(dot_i8(&b, &a), naive, "length {n} swapped");
        }
        assert_eq!(dot_i8(&[1, 2, 3], &[4, 5]), 4 + 10);
    }

    #[test]
    fn top_k_query_ties_keep_the_lower_row_first_and_into_reuses() {
        let mut m = Int8Matrix::new(2);
        assert!(m.push(&[1.0, 0.0]));
        assert!(m.push(&[1.0, 0.0]));
        assert!(m.push(&[1.0, 0.0]));
        let (q, scale) = quantise(&[1.0, 0.0]);
        let mut out: Vec<(u32, f32)> = Vec::with_capacity(2);
        let capacity = out.capacity();
        m.top_k_query_into(&q, scale, 2, |_| true, &mut out);
        assert_eq!(out.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [0, 1]);
        m.top_k_query_into(&q, scale, 2, |j| j != 0, &mut out);
        assert_eq!(out.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(out.capacity(), capacity, "the buffer is kept");
        // The owned variant skips orphans, the excluded owner and the floor.
        m.top_k_query_owned_into(&q, scale, 5, &[0, u32::MAX, 2], Some(0), 0.5, &mut out);
        assert_eq!(out.iter().map(|(j, _)| *j).collect::<Vec<_>>(), [2]);
        m.top_k_query_owned_into(&q, scale, 5, &[0, 1, 2], None, 1.1, &mut out);
        assert!(out.is_empty(), "everything is floored out");
    }
}
