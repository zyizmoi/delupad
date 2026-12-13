//! The static embedding model: a token table, averaged and normalised.

use crate::Embedder;
use crate::error::EmbedError;
use crate::tokenize::WordPiece;

/// Longest text embedded, in tokens. The rest is ignored.
const MAX_TOKENS: usize = 512;

/// A static (model2vec style) embedding model.
///
/// A text becomes tokens (`WordPiece`), each token has a row in a table, and the text vector is the
/// mean of its rows, scaled to unit length. There is no network, no attention and no GPU, so it
/// is fast (millions of tokens a second on one core) and the same on every platform. The cost
/// is quality: it knows words, not word order.
///
/// Build it from the two files of a model2vec model such as `minishlab/potion-base-8M`
/// (MIT): an int8-quantised `model.safetensors` (about 7 MB, per-row scales) or the
/// original f32 files (30 MB); both load here and on wasm32. This crate never reads
/// files or the network; the platform loader passes the bytes in.
///
/// ```
/// use delu_embed::{Embedder, StaticModel};
///
/// // A toy model: 3 tokens with 2 dimensions.
/// # fn weights(rows: &[[f32; 2]]) -> Vec<u8> {
/// #     let header = format!(
/// #         r#"{{"embeddings":{{"dtype":"F32","shape":[{},2],"data_offsets":[0,{}]}}}}"#,
/// #         rows.len(), rows.len() * 8);
/// #     let mut out = (header.len() as u64).to_le_bytes().to_vec();
/// #     out.extend(header.bytes());
/// #     for r in rows { for v in r { out.extend(v.to_le_bytes()); } }
/// #     out
/// # }
/// let model = StaticModel::from_parts(
///     &weights(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
///     "[UNK]\ncats\ndogs\n",
/// )?;
/// assert_eq!(model.dim(), 2);
/// assert_eq!(model.embed("Cats"), vec![1.0, 0.0]);
/// # Ok::<(), delu_embed::EmbedError>(())
/// ```
#[derive(Debug, Clone)]
enum Table {
    F32(Vec<f32>),
    /// Per-row symmetric int8: value = q * scales[row]. Stays quantised in RAM.
    I8 {
        q: Vec<i8>,
        scales: Vec<f32>,
    },
}

/// A static embedding model (see the crate-level example above).
#[derive(Debug)]
pub struct StaticModel {
    tokens: WordPiece,
    table: Table,
    dim: usize,
    scratch: std::sync::Mutex<Scratch>,
}

/// Clones the model with an empty scratch (its buffers refill on first use).
impl Clone for StaticModel {
    fn clone(&self) -> Self {
        Self {
            tokens: self.tokens.clone(),
            table: self.table.clone(),
            dim: self.dim,
            scratch: std::sync::Mutex::new(Scratch::default()),
        }
    }
}
/// Reused tokeniser state: token ids and the three scratch strings
/// [`WordPiece::encode_into`](crate::tokenize::WordPiece::encode_into) works
/// in. Kept behind a mutex so a model stays `Send + Sync` (the `Embedder`
/// bound) while repeat embeds allocate nothing after the first.
#[derive(Debug, Default, Clone)]
struct Scratch {
    ids: Vec<u32>,
    cleaned: String,
    norm: String,
    piece: String,
    marks: Vec<usize>,
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exp = u32::from((bits >> 10) & 0x1f);
    let frac = u32::from(bits & 0x3ff);
    let out = match (exp, frac) {
        (0, 0) => sign,
        (0, f) => {
            // Subnormal: renormalise.
            let shift = f.leading_zeros() - 21;
            let f = (f << shift) & 0x3ff;
            sign | ((113 - shift) << 23) | (f << 13)
        }
        (31, f) => sign | 0x7f80_0000 | (f << 13),
        (e, f) => sign | ((e + 112) << 23) | (f << 13),
    };
    f32::from_bits(out)
}

fn weights_err(msg: impl Into<String>) -> EmbedError {
    EmbedError::Weights(msg.into())
}

fn tensor_nums(t: &serde_json::Value, key: &str) -> Vec<usize> {
    t.get(key).and_then(|s| s.as_array()).map_or_default(|a| {
        a.iter()
            .filter_map(|v| v.as_u64().and_then(|n| usize::try_from(n).ok()))
            .collect()
    })
}

fn tensor_raw<'a>(
    json: &'a serde_json::Value,
    name: &str,
    data: &'a [u8],
) -> Result<(Vec<usize>, &'a str, &'a [u8]), EmbedError> {
    let t = json
        .get(name)
        .ok_or_else(|| weights_err(format!("no \"{name}\" tensor")))?;
    let [start, end] = tensor_nums(t, "data_offsets")[..] else {
        return Err(weights_err("bad data_offsets"));
    };
    let raw = data
        .get(start..end)
        .ok_or_else(|| weights_err("tensor data runs past the end of the file"))?;
    Ok((
        tensor_nums(t, "shape"),
        t.get("dtype").and_then(|d| d.as_str()).unwrap_or_default(),
        raw,
    ))
}

/// Reads the `embeddings` tensor of a safetensors file as `(table, rows, dim)`.
/// F32/F16/BF16 expand to f32; I8 stays quantised with its `scales` tensor.
fn read_table(bytes: &[u8]) -> Result<(Table, usize, usize), EmbedError> {
    let len_bytes: [u8; 8] = bytes
        .get(..8)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| weights_err("file too short"))?;
    let header_len = usize::try_from(u64::from_le_bytes(len_bytes))
        .map_err(|_| weights_err("header too long"))?;
    let header_end = header_len
        .checked_add(8)
        .ok_or_else(|| weights_err("header too long"))?;
    let header = bytes
        .get(8..header_end)
        .ok_or_else(|| weights_err("header runs past the end of the file"))?;
    let data = bytes.get(header_end..).unwrap_or_default();
    let json: serde_json::Value =
        serde_json::from_slice(header).map_err(|e| weights_err(format!("header: {e}")))?;
    let (dims, dtype, raw) = tensor_raw(&json, "embeddings", data)?;
    let [rows, dim] = dims[..] else {
        return Err(weights_err("\"embeddings\" must have two dimensions"));
    };
    let width = match dtype {
        "F32" => 4,
        "F16" | "BF16" => 2,
        "I8" => 1,
        other => return Err(weights_err(format!("unsupported dtype {other:?}"))),
    };
    let count = rows
        .checked_mul(dim)
        .ok_or_else(|| weights_err("shape too large"))?;
    if dim == 0 || rows == 0 || raw.len() != count.saturating_mul(width) {
        return Err(weights_err("shape does not match the data size"));
    }
    let table = match dtype {
        "F32" => Table::F32(
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
        ),
        "F16" => Table::F32(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| f16_to_f32(u16::from_le_bytes(*c)))
                .collect(),
        ),
        "I8" => {
            let (sdims, sdtype, sraw) = tensor_raw(&json, "scales", data)?;
            if sdtype != "F32" || sdims[..] != [rows] || sraw.len() != rows.saturating_mul(4) {
                return Err(weights_err("\"scales\" must be F32 with one value per row"));
            }
            let scales = sraw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            Table::I8 {
                q: raw.iter().map(|b| b.cast_signed()).collect(),
                scales,
            }
        }
        _ => Table::F32(
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| f32::from_bits(u32::from(u16::from_le_bytes(*c)) << 16))
                .collect(),
        ),
    };
    Ok((table, rows, dim))
}

impl StaticModel {
    /// Builds a model from `model.safetensors` and `vocab.txt` (one token per line).
    ///
    /// # Errors
    /// [`EmbedError::Weights`] if the weights cannot be read, and [`EmbedError::Vocab`] if the
    /// vocabulary is empty or longer than the table.
    pub fn from_parts(weights: &[u8], vocab: &str) -> Result<Self, EmbedError> {
        let (table, rows, dim) = read_table(weights)?;
        let tokens = WordPiece::from_vocab(vocab);
        if tokens.len() == 0 {
            return Err(EmbedError::Vocab("no tokens".into()));
        }
        if tokens.len() > rows {
            return Err(EmbedError::Vocab(format!(
                "{} tokens but only {rows} embedding rows",
                tokens.len()
            )));
        }
        Ok(Self {
            tokens,
            table,
            dim,
            scratch: std::sync::Mutex::new(Scratch::default()),
        })
    }

    /// Adds token `id`'s row into `out` (dequantising int8 rows on the fly).
    fn add_row(&self, id: u32, out: &mut [f32]) -> bool {
        let Ok(i) = usize::try_from(id) else {
            return false;
        };
        match &self.table {
            Table::F32(table) => {
                let Some(row) = table.get(i * self.dim..(i + 1) * self.dim) else {
                    return false;
                };
                for (s, v) in out.iter_mut().zip(row) {
                    *s += v;
                }
                true
            }
            Table::I8 { q, scales } => {
                let Some(row) = q.get(i * self.dim..(i + 1) * self.dim) else {
                    return false;
                };
                let Some(scale) = scales.get(i) else {
                    return false;
                };
                for (s, v) in out.iter_mut().zip(row) {
                    *s += f32::from(*v) * scale;
                }
                true
            }
        }
    }
}

impl Embedder for StaticModel {
    fn dim(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = Vec::new();
        self.embed_into(text, &mut v);
        v
    }

    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        // Take the scratch out for the embed and put it back after, so the
        // lock is held only to swap it, never across tokenising or pooling.
        // A poisoned lock (a panic in another embed) keeps its scratch.
        let mut scratch = {
            let mut guard = self
                .scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        scratch.ids.clear();
        self.tokens.encode_into(
            text,
            &mut scratch.ids,
            &mut scratch.cleaned,
            &mut scratch.norm,
            &mut scratch.piece,
            &mut scratch.marks,
            MAX_TOKENS,
        );
        out.clear();
        out.resize(self.dim, 0.0);
        let mut used = 0_u32;
        for id in scratch.ids.iter().take(MAX_TOKENS) {
            if Some(*id) == self.tokens.unk || Some(*id) == self.tokens.pad {
                continue;
            }
            if self.add_row(*id, out) {
                used += 1;
            }
        }
        if used > 0 {
            crate::normalise(out);
        }
        let mut guard = self
            .scratch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = scratch;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a safetensors file holding one `embeddings` tensor.
    pub(crate) fn safetensors(dtype: &str, shape: [usize; 2], data: &[u8]) -> Vec<u8> {
        let header = format!(
            r#"{{"embeddings":{{"dtype":"{dtype}","shape":[{},{}],"data_offsets":[0,{}]}}}}"#,
            shape[0],
            shape[1],
            data.len()
        );
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend(header.bytes());
        out.extend(data);
        out
    }

    pub(crate) fn f32_bytes(rows: &[&[f32]]) -> Vec<u8> {
        rows.iter()
            .flat_map(|r| r.iter().flat_map(|v| v.to_le_bytes()))
            .collect()
    }

    /// A 6-token, 3-dimension toy model.
    pub(crate) fn toy() -> StaticModel {
        let table = f32_bytes(&[
            &[0.0, 0.0, 0.0],
            &[0.0, 0.0, 0.0],
            &[1.0, 0.0, 0.0],
            &[0.9, 0.1, 0.0],
            &[0.0, 1.0, 0.0],
            &[0.0, 0.0, 1.0],
        ]);
        StaticModel::from_parts(
            &safetensors("F32", [6, 3], &table),
            "[PAD]\n[UNK]\ncats\nfelines\nrent\ntax\n",
        )
        .unwrap()
    }

    #[test]
    fn mean_of_rows_is_normalised() {
        let m = toy();
        assert_eq!(m.dim(), 3);
        let v = m.embed("cats tax");
        let r = std::f32::consts::FRAC_1_SQRT_2;
        assert!((v[0] - r).abs() < 1e-6 && (v[2] - r).abs() < 1e-6, "{v:?}");
    }

    #[test]
    fn embed_into_matches_embed_and_reuses_the_buffer() {
        let m = toy();
        let mut out = vec![9.0_f32; 7];
        let capacity = out.capacity();
        for text in ["cats tax", "Cats, TAX!", "", "zzz cats", "CAF\u{c9}"] {
            m.embed_into(text, &mut out);
            assert_eq!(out, m.embed(text), "{text:?}");
            assert_eq!(out.capacity(), capacity, "the buffer is kept: {text:?}");
        }
    }

    #[test]
    fn unknown_words_and_empty_text_give_a_zero_vector() {
        let m = toy();
        assert_eq!(m.embed("zzz qqq"), vec![0.0; 3]);
        assert_eq!(m.embed(""), vec![0.0; 3]);
        // Unknown words are skipped, not averaged in.
        assert_eq!(m.embed("zzz cats"), m.embed("cats"));
    }

    #[test]
    fn related_words_are_closer_than_unrelated_ones() {
        let m = toy();
        let near = crate::cosine(&m.embed("cats"), &m.embed("felines"));
        let far = crate::cosine(&m.embed("cats"), &m.embed("rent"));
        assert!(near > 0.9 && far < 0.2, "{near} {far}");
    }

    #[test]
    fn half_precision_tables_load() {
        // 1.0 and 0.5 in f16.
        let data: Vec<u8> = [0x3c00_u16, 0x3800, 0, 0x3c00]
            .iter()
            .flat_map(|b| b.to_le_bytes())
            .collect();
        let m = StaticModel::from_parts(&safetensors("F16", [2, 2], &data), "a\nb\n").unwrap();
        let v = m.embed("a");
        assert!(
            (v[0] - 0.894_427).abs() < 1e-5 && (v[1] - 0.447_213).abs() < 1e-5,
            "{v:?}"
        );
    }

    fn int8_safetensors(
        rows: usize,
        dim: usize,
        q: &[i8],
        scales: &[f32],
        with_scales: bool,
    ) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut header = format!(
            r#"{{"embeddings":{{"dtype":"I8","shape":[{rows},{dim}],"data_offsets":[0,{}]}}"#,
            q.len()
        );
        let mut data: Vec<u8> = q.iter().map(|v| v.cast_unsigned()).collect();
        if with_scales {
            let start = data.len();
            let _ = write!(
                header,
                r#","scales":{{"dtype":"F32","shape":[{rows}],"data_offsets":[{start},{}]}}"#,
                start + scales.len() * 4
            );
            data.extend(scales.iter().flat_map(|v| v.to_le_bytes()));
        }
        header.push('}');
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend(header.bytes());
        out.extend(data);
        out
    }

    #[test]
    fn int8_tables_load_and_pool_like_f32() {
        // Rows [1, 0] and [0, 1] as int8 with different scales: direction is exact.
        let w = int8_safetensors(2, 2, &[100, 0, 0, 50], &[0.01, 0.02], true);
        let m = StaticModel::from_parts(&w, "a\nb\n").unwrap();
        assert_eq!(m.embed("a"), vec![1.0, 0.0]);
        assert_eq!(m.embed("b"), vec![0.0, 1.0]);
        let both = m.embed("a b");
        let r = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (both[0] - r).abs() < 1e-6 && (both[1] - r).abs() < 1e-6,
            "{both:?}"
        );
    }

    #[test]
    fn int8_without_scales_is_an_error_not_a_panic() {
        let w = int8_safetensors(2, 2, &[100, 0, 0, 50], &[], false);
        assert!(matches!(
            StaticModel::from_parts(&w, "a\nb\n"),
            Err(EmbedError::Weights(_))
        ));
        let short = int8_safetensors(2, 2, &[100, 0, 0, 50], &[0.01], true);
        assert!(matches!(
            StaticModel::from_parts(&short, "a\nb\n"),
            Err(EmbedError::Weights(_))
        ));
    }
    #[test]

    fn f16_conversion_cases() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert!((f16_to_f32(0x0001) - 5.960_464_5e-8).abs() < 1e-12);
        assert!(f16_to_f32(0x7c00).is_infinite());
        assert!(f16_to_f32(0x7e00).is_nan());
    }

    #[test]
    fn bad_weights_are_errors_not_panics() {
        let good = safetensors("F32", [1, 1], &f32_bytes(&[&[1.0]]));
        let cases: Vec<Vec<u8>> = vec![
            vec![],
            vec![1, 2, 3],
            u64::MAX.to_le_bytes().to_vec(),
            100_u64.to_le_bytes().to_vec(),
            good[..good.len() - 1].to_vec(),
            safetensors("I64", [1, 1], &[0; 8]),
            safetensors("F32", [2, 1], &[0; 4]),
            safetensors("F32", [0, 0], &[]),
            {
                let mut b = 2_u64.to_le_bytes().to_vec();
                b.extend(b"{}");
                b
            },
            {
                let mut b = 3_u64.to_le_bytes().to_vec();
                b.extend(b"not");
                b
            },
        ];
        for c in cases {
            assert!(
                matches!(
                    StaticModel::from_parts(&c, "a\n"),
                    Err(EmbedError::Weights(_))
                ),
                "{c:?}"
            );
        }
    }

    #[test]
    fn vocab_must_fit_the_table() {
        let w = safetensors("F32", [1, 1], &f32_bytes(&[&[1.0]]));
        assert!(matches!(
            StaticModel::from_parts(&w, ""),
            Err(EmbedError::Vocab(_))
        ));
        assert!(matches!(
            StaticModel::from_parts(&w, "a\nb\n"),
            Err(EmbedError::Vocab(_))
        ));
    }
}
