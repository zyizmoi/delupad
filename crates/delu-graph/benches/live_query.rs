//! Live passage query bench (Connections slice C perf pass): run with
//! `cargo bench -p delu-graph --bench live_query` (sizes as arguments,
//! 152, 5,000 and 20,000 notes by default).
//!
//! Prints, per size, the per-query p50/p95 over cycling distinct passages
//! (embedding included, so the single-entry result cache never hits), the
//! same query repeated (the cache-hit path), and embedding alone. The
//! `FIXTURE` lines pin the exact hits of one fixed query so before/after
//! runs can be diffed byte for byte. Allocation counts live in
//! `tests/live_query_alloc.rs` (dhat), not here.
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a bench measures time; core code never does"
)]

use delu_embed::{Embedder, HashingEmbedder, StaticModel};
use delu_graph::{
    ExtractConfig, GraphData, SimilarConfig, SimilarityIndex, StemResolver, embed_notes, ingest,
    synthetic_vault,
};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

fn pct(mut times: Vec<Duration>, q: f64) -> Duration {
    if times.is_empty() {
        return Duration::ZERO;
    }
    times.sort_unstable();
    let i = ((times.len() as f64 * q) as usize).min(times.len() - 1);
    times[i]
}

/// The live query bench is also a gate: `cargo bench -p delu-graph` runs it
/// in the perf DAG, so a query that drifts back towards the old ~0.3 ms at
/// 5,000 notes fails the build. Budgets are about 2x the measured after
/// numbers and at most half the before numbers.
fn gate(name: &str, n: usize, us: f64, budget_us: f64) {
    println!(
        "GATE n={n} {name}_p95_us={us:.1} budget_us={budget_us:.0} {}",
        if us <= budget_us { "ok" } else { "OVER" }
    );
    assert!(
        us <= budget_us,
        "{name} p95 {us:.1} us over {budget_us:.0} us at {n} notes"
    );
}

/// A stand-in potion: whole-word vocabulary harvested from a 5,000-note
/// synthetic vault, 256 dimensions, deterministic rows. Real potion splits
/// words into subwords (more lookups per word); this still prices tokenising,
/// vocabulary lookup and mean pooling at potion scale.
fn potion_stand_in() -> StaticModel {
    let vault = synthetic_vault(5_000, 7);
    let mut words = BTreeSet::new();
    words.insert("[PAD]".to_owned());
    words.insert("[UNK]".to_owned());
    for note in &vault.notes {
        for w in note
            .text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            words.insert(w.to_ascii_lowercase());
        }
    }
    let vocab: Vec<String> = words.into_iter().collect();
    let dim = 256_usize;
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64 - 0.5
    };
    let mut data = Vec::with_capacity(vocab.len() * dim * 4);
    for _ in 0..vocab.len() * dim {
        data.extend((next() as f32).to_le_bytes());
    }
    let header = format!(
        r#"{{"embeddings":{{"dtype":"F32","shape":[{},{}],"data_offsets":[0,{}]}}}}"#,
        vocab.len(),
        dim,
        data.len()
    );
    let mut weights = (header.len() as u64).to_le_bytes().to_vec();
    weights.extend(header.bytes());
    weights.extend(data);
    StaticModel::from_parts(&weights, &vocab.join("\n")).unwrap()
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![152, 5_000, 20_000]
    } else {
        sizes
    };
    let model = potion_stand_in();
    for n in sizes {
        let v = synthetic_vault(n, 7);
        let resolver = StemResolver::new(v.notes.iter().map(|x| &x.key));
        let mut data = GraphData::default();
        let parsed = ingest(&v.notes, &resolver, &ExtractConfig::default(), 0, &mut data);
        let emb = HashingEmbedder::new(384);
        let embedded = embed_notes(&emb, &parsed, None);
        let rows: Vec<_> = parsed.iter().map(|p| p.node).zip(embedded).collect();
        let index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());
        let queries: Vec<String> = parsed[10..41.min(parsed.len())]
            .iter()
            .filter_map(|p| p.passages.first().map(|b| b.text.clone()))
            .collect();
        assert_ne!(queries.len(), 0, "the synthetic vault must yield passages");
        let exclude = parsed[0].key.clone();

        let fixed = index.query_passages(&emb, &exclude, &queries[0], 5);
        for h in &fixed {
            println!(
                "FIXTURE n={n} key={} block={} bytes={}..{} score_bits={:08x}",
                h.key.as_str(),
                h.block,
                h.bytes.start,
                h.bytes.end,
                h.score.to_bits()
            );
        }

        let mut miss: Vec<Duration> = Vec::new();
        for _ in 0..10 {
            for q in &queries {
                let t = Instant::now();
                let hits = index.query_passages(&emb, &exclude, q, 5);
                miss.push(t.elapsed());
                std::hint::black_box(hits.len());
            }
        }
        let mut repeat: Vec<Duration> = Vec::new();
        for _ in 0..100 {
            let t = Instant::now();
            let hits = index.query_passages(&emb, &exclude, &queries[0], 5);
            repeat.push(t.elapsed());
            std::hint::black_box(hits.len());
        }
        let mut embed_only: Vec<Duration> = Vec::new();
        for _ in 0..10 {
            for q in &queries {
                let t = Instant::now();
                let vec = emb.embed(q);
                embed_only.push(t.elapsed());
                std::hint::black_box(vec.len());
            }
        }
        let mut potion: Vec<Duration> = Vec::new();
        for _ in 0..10 {
            for q in &queries {
                let t = Instant::now();
                let vec = model.embed(q);
                potion.push(t.elapsed());
                std::hint::black_box(vec.len());
            }
        }

        let us = |d: Duration| d.as_secs_f64() * 1_000_000.0;
        let miss_p95 = us(pct(miss.clone(), 0.95));
        println!(
            "LIVE n={n} queries={} miss_p50_us={:.1} miss_p95_us={:.1} repeat_p50_us={:.1} repeat_p95_us={:.1} embed_hash_p50_us={:.1} embed_hash_p95_us={:.1} embed_potion_p50_us={:.1} embed_potion_p95_us={:.1}",
            queries.len(),
            us(pct(miss.clone(), 0.50)),
            miss_p95,
            us(pct(repeat.clone(), 0.50)),
            us(pct(repeat, 0.95)),
            us(pct(embed_only.clone(), 0.50)),
            us(pct(embed_only, 0.95)),
            us(pct(potion.clone(), 0.50)),
            us(pct(potion, 0.95)),
        );

        // The full potion path: index built with the same static model that
        // embeds the query, so `query_passages` includes tokenisation,
        // vocabulary lookup and mean pooling in its time.
        let model_embedded = embed_notes(&model, &parsed, None);
        let model_rows: Vec<_> = parsed.iter().map(|p| p.node).zip(model_embedded).collect();
        let model_index = SimilarityIndex::build(model_rows, model.dim(), SimilarConfig::default());
        let model_fixed = model_index.query_passages(&model, &exclude, &queries[0], 5);
        for h in &model_fixed {
            println!(
                "FIXTURE_MODEL n={n} key={} block={} bytes={}..{} score_bits={:08x}",
                h.key.as_str(),
                h.block,
                h.bytes.start,
                h.bytes.end,
                h.score.to_bits()
            );
        }
        let mut model_miss: Vec<Duration> = Vec::new();
        for _ in 0..10 {
            for q in &queries {
                let t = Instant::now();
                let hits = model_index.query_passages(&model, &exclude, q, 5);
                model_miss.push(t.elapsed());
                std::hint::black_box(hits.len());
            }
        }
        let mut model_repeat: Vec<Duration> = Vec::new();
        for _ in 0..100 {
            let t = Instant::now();
            let hits = model_index.query_passages(&model, &exclude, &queries[0], 5);
            model_repeat.push(t.elapsed());
            std::hint::black_box(hits.len());
        }
        let model_miss_p95 = us(pct(model_miss.clone(), 0.95));
        println!(
            "LIVE_MODEL n={n} queries={} miss_p50_us={:.1} miss_p95_us={:.1} repeat_p50_us={:.1} repeat_p95_us={:.1}",
            queries.len(),
            us(pct(model_miss.clone(), 0.50)),
            model_miss_p95,
            us(pct(model_repeat.clone(), 0.50)),
            us(pct(model_repeat, 0.95)),
        );
        let (hashing_budget, potion_budget) = match n {
            152 => (30.0, 60.0),
            5_000 => (260.0, 180.0),
            20_000 => (700.0, 600.0),
            _ => (f64::INFINITY, f64::INFINITY),
        };
        gate("live_hash_miss", n, miss_p95, hashing_budget);
        gate("live_potion_miss", n, model_miss_p95, potion_budget);
    }
}
