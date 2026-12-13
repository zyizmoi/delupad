# Local embeddings: decision record

Used for two things in Delu (BRIEF §5.4, §5.6, phase 4): finding earlier notes that mean something close to the paragraph being read (for contradictions), and dropping a new margin note that says the same as one already there (similarity above 0.9). Both run on the device with no network, and both are off unless the person turns contradiction search on.

## Choice: a static model, our own small loader

| Option | Verdict |
|---|---|
| `model2vec-rs` 0.5.1 (MIT) | Works, but depends on `tokenizers` (a large dependency, not made for wasm32 builds) and `anyhow`, and optionally `hf-hub` and `ureq` for downloads. Used as the **reference** to check our loader against. |
| ONNX sentence models (MiniLM and friends) | Better meaning, but tens to hundreds of MB, a runtime, and slow startup. Not needed for "is this block about the same thing". |
| Our own `delu-embed` loader for model2vec files | **Chosen.** About 300 lines: safetensors header parsing, a BERT WordPiece tokenizer (lower-case, accents stripped, CJK spaced out), mean pooling, unit length. Only `serde_json`, `thiserror` and `unicode-normalization`. Pure Rust, no I/O, so it builds for `wasm32-unknown-unknown`. |

The loader is checked against `model2vec-rs` 0.5.1 on the real model: the first components of the vectors for four test sentences (with accents, an em dash, digits and CJK) match to 1e-4. The check is the ignored test `crates/delu-embed/tests/real_model.rs`.

## The model

[`minishlab/potion-base-8M`](https://huggingface.co/minishlab/potion-base-8M)

| | |
|---|---|
| Licence | MIT (model card and `model2vec`) |
| Tokenizer | BERT uncased WordPiece, 29,528 tokens (from `BAAI/bge-base-en-v1.5`) |
| Vectors | 256 dimensions, f32, unit length |
| Files needed | `model.safetensors` 30,236,760 bytes (about 30 MB), `vocab.txt` 219,690 bytes |
| Language | English only. A multilingual model (`potion-multilingual-128M`, MIT) is much larger (128M parameters); not needed while the app is English-only at launch |

Measured on an Apple Silicon laptop (release build, one thread, `cargo test -p delu-embed --release --test real_model -- --ignored --nocapture`):

| Step | Time |
|---|---|
| Parse the 30 MB weights and vocabulary | about 11 to 13 ms (plus reading the file from disk) |
| Embed 20,000 paragraph-sized texts | 125 to 155 ms (about 130,000 a second) |
| Brute-force search over 20,000 stored vectors | about 3.5 to 4 ms |
| Memory | 30 MB for the table (f32) plus 1 byte per dimension per indexed block: 100,000 blocks use about 25 MB |

Similarity on sentences, same model: on one topic 0.50 to 0.69, unrelated 0.04 to 0.12. The reader keeps a block only when similarity is at least **0.4** (`MIN_SIMILARITY` in `delu-reader`); two notes are "the same" above **0.9** (`DEDUPE_THRESHOLD`).

## Int8 form (loader-ready, not yet the download)

`tools/convert_potion_int8.py` converts the f32 safetensors to per-row symmetric int8 (one f32 scale per token row): 7,677,440 bytes total (SHA-256 `54c4a6cecc8eb7ad04670de722d7b9f73ee605be6a6bebdb362bd857865f7d35`, 14 Dec 2026), vocab unchanged. `delu-embed` reads both forms on native and wasm32 and keeps int8 rows quantised in RAM (7.7 MB table instead of 30 MB); f16/f32 files, including caches downloaded by older builds, keep working.

Rechecked on the real model (14 Dec 2026, ignored test above plus a Python probe over 12 sentences): related pair 0.511 (f32) → 0.510 (int8), unrelated 0.079 → 0.080; pairwise cosine drift mean 0.0001, max 0.0004; first-component drift vs the f32 reference up to ~6e-4. The 0.4 gate and 0.9 dedupe threshold are unchanged — drift is two orders below either margin. Int8 parse measured 6.8 ms (f32: 27 ms on the same run).

**Switching the download pin to int8 (once a host exists).** Owner decision 14 Dec 2026: keep downloading the 30 MB f32 files from `minishlab/potion-base-8M` for now; no upload was made and no new pin was set. To switch: (1) upload `model-int8.safetensors` (7,677,440 B, SHA above) and the unchanged `vocab.txt` to a Delupad-controlled public HTTPS host; (2) in `apps/delu-pad/src/delu_sync/embed.rs` replace `MODEL_FILES` with the int8 safetensors pin (new bytes + SHA-256, new URL) and the same vocab pin; (3) change every "30 MB" copy site to "7 MB" (Settings graph page and Delu AI row, graph notice, web stub row); (4) old installs re-download once — the pinned bytes change, so the cached f32 file fails the check and is replaced by the 7.9 MB int8 file; the loader itself needs no change. Never pin the beta downloads Worker URL in shipped code.

What a static model cannot do: it knows words, not word order or negation. "Parking mandates raise rents" and "Parking mandates do not raise rents" are almost the same vector. That is fine here, because the embedding only picks *which earlier notes to show the language model*; the model then decides whether there is a contradiction. It is also why dedupe uses a high threshold.

## How it is wired

- **`delu-embed`** (wasm-clean): `Embedder` trait, `StaticModel` (built from the bytes of the two files), `LazyEmbedder` (loads on first use, once, and remembers a failure), `FlatIndex` (int8 rows with a scale each, brute-force search), `HashingEmbedder` (a model-free test double).
- **`delu-native`**: `lazy_static_model(dir)` reads `model.safetensors` and `vocab.txt` from a folder. Where the folder comes from (bundled, or downloaded once with the person's consent) is the app's decision; nothing here reaches the network.
- **`delu-reader`**: `ReaderSession::set_embedder(Some(..))` switches earlier-note retrieval from keyword overlap to nearest neighbours by meaning, and drops a new note whose quote means the same as one already in the note. `set_embedder(None)` goes back to keywords. If the model cannot load, the reader falls back to keywords by itself. The model is not loaded until the first run that needs related notes.
- The vector index is kept in step with the vault: a note is re-embedded only when its text changed.

## Tests

No test downloads anything. Unit tests build a tiny safetensors file in memory; reader tests use a concept-table double that makes "tenants" and "renters" neighbours; the real-model tests are `#[ignore]` and read files from `crates/delu-embed/models/potion-base-8M/` (git-ignored; fetch the two files by hand to run them).

## Not done yet

- (Done) The desktop app has the setting (Settings > Vault and files > Earlier-note search) and downloads the model on first use from a pinned URL with a SHA-256 check (apps/delu-pad/src/delu_sync/embed.rs). The web build still uses keywords.
- A persisted index on disk. The int8 table form is done in the loader (above); switching the download pin waits for a host. The index is rebuilt in memory when the reader first needs it; at the measured speed that is about a second per 100,000 blocks.
