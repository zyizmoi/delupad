//! Checks against the real `minishlab/potion-base-8M` files. Ignored by default: the files are
//! 30 MB (f32) and tests never download anything.
//!
//! To run: put `model.safetensors` and `vocab.txt` in `crates/delu-embed/models/potion-base-8M/`
//! (the folder is git-ignored), then `cargo test -p delu-embed -- --ignored --nocapture`.
//! The int8-converted file (`tools/convert_potion_int8.py`) loads too; the reference-vector
//! test's 1e-4 tolerance is f32-only (int8 components drift by ~6e-4, checked 14 Dec 2026).

// Reason: this ignored test measures wall-clock speed and only ever runs natively.
#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::time::Instant;

use delu_embed::{Embedder, FlatIndex, StaticModel, cosine};

fn load() -> StaticModel {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models/potion-base-8M");
    let weights = std::fs::read(dir.join("model.safetensors"))
        .expect("put potion-base-8M files in crates/delu-embed/models/potion-base-8M/");
    let vocab = std::fs::read_to_string(dir.join("vocab.txt")).expect("vocab.txt");
    let t = Instant::now();
    let model = StaticModel::from_parts(&weights, &vocab).expect("model loads");
    println!(
        "parsed {} bytes of weights in {:?}",
        weights.len(),
        t.elapsed()
    );
    model
}

const SENTENCES: [&str; 4] = [
    "Parking mandates raise housing costs for renters.",
    "Café owners in Zürich — naïve, 2024! 中文 test.",
    "Tomato seedlings need six hours of sun.",
    "Rent control reduces the supply of homes",
];

#[test]
#[ignore = "needs the 30 MB potion-base-8M files, see the module docs"]
fn matches_model2vec_reference_vectors() {
    // First components from model2vec-rs 0.5.1 (the reference implementation) on the same files.
    let reference: [[f32; 3]; 4] = [
        [0.030_296_933, 0.348_117_86, 0.116_909_63],
        [0.155_665_58, 0.129_567_8, 0.009_115_204],
        [0.135_744_44, -0.081_159_34, 0.143_945_56],
        [0.012_362_732, 0.344_206_33, 0.174_179_58],
    ];
    let m = load();
    assert_eq!(m.dim(), 256);
    for (text, want) in SENTENCES.iter().zip(reference) {
        let got = m.embed(text);
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-4, "{text}: {g} vs {w}");
        }
    }
}

#[test]
#[ignore = "needs the 30 MB potion-base-8M files, see the module docs"]
fn related_sentences_rank_above_unrelated_ones_and_speed() {
    let m = load();
    let q = m.embed(SENTENCES[0]);
    let related = cosine(&q, &m.embed(SENTENCES[3]));
    let unrelated = cosine(&q, &m.embed(SENTENCES[2]));
    println!("related {related:.3}, unrelated {unrelated:.3}");
    assert!(related > unrelated + 0.1, "{related} vs {unrelated}");
    for (a, b) in [
        (
            "Parking mandates raise housing costs for renters.",
            "Removing parking minimums makes homes cheaper to build.",
        ),
        (
            "Parking mandates raise housing costs for renters.",
            "Parking requirements have no effect on what tenants pay.",
        ),
        (
            "The meeting is on Tuesday at noon.",
            "Tomato seedlings need six hours of sun.",
        ),
        (
            "I think remote work makes teams more productive.",
            "Remote work hurts team productivity and collaboration.",
        ),
        (
            "I think remote work makes teams more productive.",
            "Parking mandates raise housing costs for renters.",
        ),
    ] {
        println!("{:.3}  {a} | {b}", cosine(&m.embed(a), &m.embed(b)));
    }

    // Speed: embed 20,000 paragraph-sized texts and search them.
    let texts: Vec<String> = (0..20_000)
        .map(|i| {
            format!(
                "{} Paragraph number {i} about housing, rent and zoning in the city.",
                SENTENCES[i % 4]
            )
        })
        .collect();
    let t = Instant::now();
    let mut index = FlatIndex::new(m.dim());
    for (i, text) in texts.iter().enumerate() {
        index.add(i, &m.embed(text));
    }
    let embed_time = t.elapsed();
    let t = Instant::now();
    let hits = index.search(&q, 5);
    let search_time = t.elapsed();
    println!(
        "embedded {} texts in {embed_time:?}; search over {} rows took {search_time:?}",
        texts.len(),
        index.len()
    );
    assert_eq!(hits.len(), 5);
}
