#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap pure function; `#[must_use]` on each adds noise.
#![allow(clippy::must_use_candidate)]
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(test, allow(clippy::assert_is_empty, clippy::float_cmp))]
//! Local text embeddings: find notes that mean something similar, with no network.
//!
//! * [`Embedder`]: text in, unit vector out.
//! * [`StaticModel`]: a model2vec style static model (token table, mean pooling) built from the
//!   bytes of `model.safetensors` and `vocab.txt`. Pure Rust, no I/O, so it builds for
//!   `wasm32-unknown-unknown`.
//! * [`LazyEmbedder`]: loads the model on first use, so a user who keeps contradiction search
//!   off never pays for it.
//! * [`FlatIndex`]: an int8 table of vectors with brute-force nearest-neighbour search.
//! * [`HashingEmbedder`]: a model-free test double.
//!
//! # The model
//!
//! The default model is [`minishlab/potion-base-8M`](https://huggingface.co/minishlab/potion-base-8M):
//! MIT licence, 29,528 tokens by 256 dimensions in f32 (30.2 MB `model.safetensors`, 0.2 MB
//! `vocab.txt`), English. See `docs/architecture/embeddings.md` for measured speed and the decision record.
//! The files are fetched or bundled by the platform layer, never by this crate.
//!
//! No threads, clock, files or randomness here.
//!
//! ```
//! use delu_embed::{Embedder, FlatIndex, HashingEmbedder};
//!
//! let e = HashingEmbedder::new(64);
//! let mut index = FlatIndex::new(e.dim());
//! index.add("rent", &e.embed("rent caps reduce housing supply"));
//! index.add("soil", &e.embed("compost improves garden soil"));
//! let hits = index.search(&e.embed("do rent caps cut housing supply?"), 1);
//! assert_eq!(hits[0].key, &"rent");
//! ```

mod error;
mod hashing;
mod index;
mod lazy;
mod model;
mod tokenize;

pub use error::EmbedError;
pub use hashing::HashingEmbedder;
pub use index::{FlatIndex, Hit};
pub use lazy::LazyEmbedder;
pub use model::StaticModel;

/// Two blocks whose cosine similarity is above this say the same thing (BRIEF §5.4).
pub const DEDUPE_THRESHOLD: f32 = 0.9;

/// Cosine similarity at which an earlier block counts as strongly related, close enough that a
/// contradiction with it is worth a model call. Measured on `potion-base-8M` on the eval set
/// (4 Dec 2026): paragraphs with a planted earlier note scored 0.52 to 0.92 (two of eight, 0.38
/// and 0.41, lower), every other paragraph at most 0.44.
pub const STRONG_SIMILARITY: f32 = 0.5;

/// Turns text into a vector.
///
/// Implementations return vectors of length [`dim`](Self::dim), scaled to unit length (a text
/// with nothing to embed gives all zeros). They must not block on the network.
pub trait Embedder: Send + Sync {
    /// Length of the vectors this embedder returns.
    fn dim(&self) -> usize;

    /// The vector for `text`. Empty if the embedder is not [`available`](Self::available).
    fn embed(&self, text: &str) -> Vec<f32>;

    /// The vector for `text`, written into `out` (its capacity is kept, so a
    /// caller with a reused buffer embeds without allocating). The default
    /// collects [`embed`](Self::embed); embedders with scratch state override
    /// it. `out` ends up exactly as `embed` would return it: same length,
    /// same values, empty when not [`available`](Self::available).
    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        out.clear();
        out.extend(self.embed(text));
    }

    /// True if this embedder can embed. Lazy embedders load their model here, so call it only
    /// once the user has turned the feature on.
    fn available(&self) -> bool {
        true
    }
}

/// Scales `v` to unit length. Returns `false` (and leaves `v` alone) if it is all zeros or
/// not finite.
pub(crate) fn normalise(v: &mut [f32]) -> bool {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 && norm.is_finite() {
        for x in v.iter_mut() {
            *x /= norm;
        }
        true
    } else {
        false
    }
}

/// Cosine similarity of two vectors; 0.0 if their lengths differ or either is all zeros.
///
/// ```
/// assert!((delu_embed::cosine(&[1.0, 0.0], &[1.0, 1.0]) - 0.707).abs() < 0.001);
/// assert_eq!(delu_embed::cosine(&[1.0], &[1.0, 0.0]), 0.0);
/// ```
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na > 0.0 && nb > 0.0 {
        dot / (na * nb)
    } else {
        0.0
    }
}

/// True if two texts mean nearly the same thing: cosine similarity above [`DEDUPE_THRESHOLD`].
///
/// ```
/// use delu_embed::{HashingEmbedder, is_near_duplicate};
///
/// let e = HashingEmbedder::new(128);
/// assert!(is_near_duplicate(&e, "Parking mandates raise rents.", "parking mandates raise rents"));
/// assert!(!is_near_duplicate(&e, "Parking mandates raise rents.", "Tomatoes need sun."));
/// ```
pub fn is_near_duplicate(embedder: &dyn Embedder, a: &str, b: &str) -> bool {
    cosine(&embedder.embed(a), &embedder.embed(b)) > DEDUPE_THRESHOLD
}
