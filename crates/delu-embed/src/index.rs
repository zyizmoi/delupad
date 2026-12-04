//! An int8 flat index: every vector scanned, nothing approximate except the quantisation.

use crate::normalise;

/// A search result: the key of a stored vector and its cosine similarity to the query.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit<'a, K> {
    /// The key given to [`FlatIndex::add`].
    pub key: &'a K,
    /// Cosine similarity, in about -1.0..=1.0 (int8 rounding adds an error near 0.005).
    pub score: f32,
}

/// Vectors stored as one int8 row each plus a scale, searched by brute force.
///
/// A vault holds a few thousand to a few hundred thousand blocks, and a scan of 100k rows of
/// 256 dimensions takes a few milliseconds, so there is no graph or clustering to keep in
/// step with edits. Memory is one byte per dimension: 100k blocks of 256 dimensions use 25 MB.
///
/// ```
/// use delu_embed::FlatIndex;
///
/// let mut index = FlatIndex::new(2);
/// index.add("east", &[1.0, 0.0]);
/// index.add("north", &[0.0, 1.0]);
/// let hits = index.search(&[0.9, 0.1], 1);
/// assert_eq!(hits[0].key, &"east");
/// assert!(hits[0].score > 0.99);
/// ```
#[derive(Debug, Clone)]
pub struct FlatIndex<K> {
    dim: usize,
    keys: Vec<K>,
    scales: Vec<f32>,
    rows: Vec<i8>,
}

impl<K> FlatIndex<K> {
    /// An empty index for vectors of `dim` dimensions.
    pub fn new(dim: usize) -> Self {
        Self {
            dim,
            keys: Vec::new(),
            scales: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Number of stored vectors.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True if nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Stores a vector (scaled to unit length first). A vector of the wrong size, or all
    /// zeros, is not stored and `false` is returned.
    pub fn add(&mut self, key: K, vector: &[f32]) -> bool {
        if vector.len() != self.dim || self.dim == 0 {
            return false;
        }
        let mut v = vector.to_vec();
        if !normalise(&mut v) {
            return false;
        }
        let peak = v.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        let scale = peak / 127.0;
        #[allow(clippy::cast_possible_truncation)]
        // Reason: |v / scale| <= 127 by construction, so the cast cannot overflow.
        self.rows
            .extend(v.iter().map(|x| (x / scale).round() as i8));
        self.scales.push(scale);
        self.keys.push(key);
        true
    }

    /// Keeps only the vectors whose key satisfies `keep`.
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        let old_keys = std::mem::take(&mut self.keys);
        let old_scales = std::mem::take(&mut self.scales);
        let old_rows = std::mem::take(&mut self.rows);
        for ((key, scale), row) in old_keys
            .into_iter()
            .zip(old_scales)
            .zip(old_rows.chunks_exact(self.dim.max(1)))
        {
            if keep(&key) {
                self.keys.push(key);
                self.scales.push(scale);
                self.rows.extend_from_slice(row);
            }
        }
    }

    /// The `k` most similar vectors to `query` for which `filter` returns true, best first.
    /// Ties keep insertion order. A query of the wrong size or all zeros finds nothing.
    pub fn search_by(
        &self,
        query: &[f32],
        k: usize,
        mut filter: impl FnMut(&K) -> bool,
    ) -> Vec<Hit<'_, K>> {
        let mut q = query.to_vec();
        if k == 0 || q.len() != self.dim || !normalise(&mut q) {
            return Vec::new();
        }
        let mut scored: Vec<(&K, f32)> = Vec::new();
        for ((key, scale), row) in self
            .keys
            .iter()
            .zip(&self.scales)
            .zip(self.rows.chunks_exact(self.dim))
        {
            if !filter(key) {
                continue;
            }
            let dot: f32 = row.iter().zip(&q).map(|(a, b)| f32::from(*a) * b).sum();
            scored.push((key, dot * scale));
        }
        // A stable sort keeps insertion order among equal scores.
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored
            .into_iter()
            .take(k)
            .map(|(key, score)| Hit { key, score })
            .collect()
    }

    /// The `k` most similar vectors to `query`, best first.
    pub fn search(&self, query: &[f32], k: usize) -> Vec<Hit<'_, K>> {
        self.search_by(query, k, |_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> FlatIndex<&'static str> {
        let mut i = FlatIndex::new(3);
        assert!(i.add("x", &[1.0, 0.0, 0.0]));
        assert!(i.add("xy", &[1.0, 1.0, 0.0]));
        assert!(i.add("y", &[0.0, 5.0, 0.0]));
        assert!(i.add("x again", &[2.0, 0.0, 0.0]));
        i
    }

    #[test]
    fn nearest_first_with_stable_ties() {
        let i = index();
        let hits = i.search(&[1.0, 0.0, 0.0], 3);
        let keys: Vec<_> = hits.iter().map(|h| *h.key).collect();
        assert_eq!(keys, ["x", "x again", "xy"]);
        assert!((hits[0].score - 1.0).abs() < 0.01);
        assert!((hits[2].score - 0.707).abs() < 0.01);
    }

    #[test]
    fn filter_and_k() {
        let i = index();
        let hits = i.search_by(&[1.0, 0.0, 0.0], 10, |k| !k.starts_with('x'));
        assert_eq!(hits.len(), 1);
        assert_eq!(*hits[0].key, "y");
        assert!(i.search(&[1.0, 0.0, 0.0], 0).is_empty());
        assert_eq!(i.search(&[1.0, 0.0, 0.0], 100).len(), 4);
    }

    #[test]
    fn bad_input_is_ignored() {
        let mut i = index();
        assert!(!i.add("short", &[1.0]));
        assert!(!i.add("zero", &[0.0, 0.0, 0.0]));
        assert_eq!(i.len(), 4);
        assert!(i.search(&[1.0], 3).is_empty());
        assert!(i.search(&[0.0, 0.0, 0.0], 3).is_empty());
        assert!(!FlatIndex::<u8>::new(0).add(1, &[]));
        assert!(FlatIndex::<u8>::new(0).is_empty());
    }

    #[test]
    fn retain_drops_rows_and_keeps_the_rest_aligned() {
        let mut i = index();
        i.retain(|k| *k != "xy");
        assert_eq!(i.len(), 3);
        let hits = i.search(&[0.0, 1.0, 0.0], 1);
        assert_eq!(*hits[0].key, "y");
        assert!((hits[0].score - 1.0).abs() < 0.01);
        i.retain(|_| false);
        assert!(i.is_empty());
        assert!(i.search(&[1.0, 0.0, 0.0], 1).is_empty());
    }
}
