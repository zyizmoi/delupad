//! A model-free embedder: hashed bags of words.

use crate::{Embedder, normalise};

/// Feature hashing of lowercase words (3 letters or more) into `dim` buckets.
///
/// It needs no model file and has no sense of meaning: two texts are close only if they share
/// words. Use it as a test double, or as a stand-in until a real model is loaded.
///
/// ```
/// use delu_embed::{Embedder, HashingEmbedder, cosine};
///
/// let e = HashingEmbedder::new(128);
/// let a = e.embed("parking mandates raise rents");
/// let b = e.embed("parking mandates raise housing costs");
/// let c = e.embed("tomato seedlings need sun");
/// assert!(cosine(&a, &b) > cosine(&a, &c));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashingEmbedder {
    dim: usize,
}

impl HashingEmbedder {
    /// An embedder with `dim` buckets (at least 1).
    pub fn new(dim: usize) -> Self {
        Self { dim: dim.max(1) }
    }
}

fn fnv1a(word: &str) -> u64 {
    word.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Embedder for HashingEmbedder {
    fn dim(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = Vec::new();
        self.embed_into(text, &mut v);
        v
    }

    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        out.clear();
        out.resize(self.dim, 0.0);
        for word in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3)
        {
            let h = if word.is_ascii() {
                // The lowercased bytes, without allocating the lowered word.
                word.bytes()
                    .map(|b| b.to_ascii_lowercase())
                    .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
                    })
            } else {
                fnv1a(&word.to_lowercase())
            };
            // Reason: the modulo keeps the bucket below `dim`, which is a usize.
            #[allow(clippy::cast_possible_truncation)]
            let bucket = (h % self.dim as u64) as usize;
            if let Some(slot) = out.get_mut(bucket) {
                *slot += if (h >> 63) == 0 { 1.0 } else { -1.0 };
            }
        }
        normalise(out);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fnv1a_is_fnv1a_64() {
        // The published FNV-1a 64 vectors: bucket assignment depends on the exact algorithm.
        assert_eq!(super::fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(super::fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(super::fnv1a("foobar"), 0x8594_4171_f739_67e8);
    }
}
