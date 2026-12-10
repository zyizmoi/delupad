//! Allocation counts of one live passage query (Connections slice C perf
//! pass), counted with dhat in testing mode, as in delu-annot's
//! `merge_cost` test: this file needs no `unsafe`, and the crate keeps
//! `#![forbid(unsafe_code)]`.
//!
//! The owned return type sets the floor: one `Vec` plus one owned `NoteKey`
//! per hit. A repeated query (the cached path) must allocate exactly that
//! floor and must not embed again; a fresh query over warm buffers may also
//! allocate the cached copy (result clone plus the stored query text).
//! Both the hashing stand-in and a static potion-shaped model are measured:
//! the latter is the full embedding path.
#![allow(
    clippy::unwrap_used,
    clippy::print_stderr,
    clippy::cast_precision_loss,
    reason = "a dhat probe prints its counts and casts only synthetic values through 17 to f32"
)]

use delu_embed::{Embedder, HashingEmbedder, StaticModel};
use delu_graph::{
    ExtractConfig, GraphData, NoteKey, NoteSource, SimilarConfig, SimilarityIndex, StemResolver,
    embed_notes, ingest,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const TEXT_A: &str = "# A\n\nRent caps reduce housing supply in cities where tenants struggle.\n";
const PASSAGE_A: &str = "Rent caps reduce housing supply in cities where tenants struggle.";
const TEXT_B: &str = "# B\n\nRent caps reduce housing supply in cities where tenants struggle.\n";
const PASSAGE_C: &str = "Rent caps ease housing costs for tenants in large cities.";

struct Counting(HashingEmbedder, AtomicUsize);

impl Embedder for Counting {
    fn dim(&self) -> usize {
        self.0.dim()
    }
    fn embed(&self, text: &str) -> Vec<f32> {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.embed(text)
    }

    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.embed_into(text, out);
    }
}

/// A tiny model2vec stand-in: one row per word of the fixture, so tokenising,
/// vocabulary lookup and pooling all run on the measured path.
fn tiny_model() -> StaticModel {
    let mut words: BTreeSet<String> = BTreeSet::new();
    words.insert("[PAD]".to_owned());
    words.insert("[UNK]".to_owned());
    for text in [TEXT_A, TEXT_B, PASSAGE_C] {
        for word in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            words.insert(word.to_ascii_lowercase());
        }
    }
    let vocab: Vec<String> = words.into_iter().collect();
    let dim = 16_usize;
    let mut data = Vec::with_capacity(vocab.len() * dim * 4);
    for r in 0..vocab.len() {
        for d in 0..dim {
            // Always positive: the mean of any token set has a direction.
            let value = 0.1 + ((r * 7 + d * 13) % 17) as f32 * 0.01;
            data.extend(value.to_le_bytes());
        }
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

fn fixture() -> (
    SimilarityIndex,
    Counting,
    SimilarityIndex,
    StaticModel,
    NoteKey,
) {
    let entries = [("a.md", TEXT_A), ("b.md", TEXT_B), ("c.md", PASSAGE_C)];
    let notes: Vec<NoteSource> = entries
        .iter()
        .map(|(k, t)| NoteSource::new(NoteKey::new(*k).unwrap(), (*t).to_owned()))
        .collect();
    let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    let mut g = GraphData::default();
    let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    let emb = Counting(HashingEmbedder::new(256), AtomicUsize::new(0));
    let embedded = embed_notes(&emb, &parsed, None);
    let rows: Vec<_> = parsed.iter().map(|p| p.node).zip(embedded).collect();
    let index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());

    let model = tiny_model();
    let model_embedded = embed_notes(&model, &parsed, None);
    let model_rows: Vec<_> = parsed.iter().map(|p| p.node).zip(model_embedded).collect();
    let model_index = SimilarityIndex::build(model_rows, model.dim(), SimilarConfig::default());
    (
        index,
        emb,
        model_index,
        model,
        NoteKey::new("a.md").unwrap(),
    )
}

#[test]
fn live_query_allocations_stay_at_the_result_floor() {
    let (index, emb, model_index, model, exclude) = fixture();
    // Warm every reusable buffer and the cache slot before counting.
    let first = index.query_passages(&emb, &exclude, PASSAGE_A, 5);
    let warm = index.query_passages(&emb, &exclude, PASSAGE_C, 5);
    let model_first = model_index.query_passages(&model, &exclude, PASSAGE_A, 5);
    let model_warm = model_index.query_passages(&model, &exclude, PASSAGE_C, 5);
    assert!(
        !first.is_empty() || !warm.is_empty(),
        "fixture produces hits"
    );
    assert!(
        !model_first.is_empty() || !model_warm.is_empty(),
        "potion fixture produces hits"
    );
    let embeds_after_warm = emb.1.load(Ordering::Relaxed);

    let _profiler = dhat::Profiler::builder().testing().build();

    let before = dhat::HeapStats::get().total_blocks;
    let repeated = index.query_passages(&emb, &exclude, PASSAGE_C, 5);
    let repeat_blocks = dhat::HeapStats::get().total_blocks - before;
    let embeds_after_repeat = emb.1.load(Ordering::Relaxed);

    let before = dhat::HeapStats::get().total_blocks;
    let queried = index.query_passages(&emb, &exclude, PASSAGE_A, 5);
    let miss_blocks = dhat::HeapStats::get().total_blocks - before;
    let embeds_after_miss = emb.1.load(Ordering::Relaxed);

    let before = dhat::HeapStats::get().total_blocks;
    let model_repeated = model_index.query_passages(&model, &exclude, PASSAGE_C, 5);
    let model_repeat_blocks = dhat::HeapStats::get().total_blocks - before;

    let before = dhat::HeapStats::get().total_blocks;
    let model_queried = model_index.query_passages(&model, &exclude, PASSAGE_A, 5);
    let model_miss_blocks = dhat::HeapStats::get().total_blocks - before;

    eprintln!(
        "ALLOC repeat_blocks={repeat_blocks} miss_blocks={miss_blocks} model_repeat_blocks={model_repeat_blocks} model_miss_blocks={model_miss_blocks} hits={} model_hits={} embeds_repeat={} embeds_miss={}",
        repeated.len(),
        model_repeated.len(),
        embeds_after_repeat - embeds_after_warm,
        embeds_after_miss - embeds_after_repeat,
    );
    assert_eq!(repeated, warm, "a repeated query returns the same hits");
    assert_eq!(queried, first, "a fresh query returns the same hits");
    assert_eq!(
        model_repeated, model_warm,
        "a repeated potion query returns the same hits"
    );
    assert_eq!(
        model_queried, model_first,
        "a fresh potion query returns the same hits"
    );
    assert_eq!(
        embeds_after_repeat, embeds_after_warm,
        "a repeated query does not embed again"
    );
    assert_eq!(
        embeds_after_miss - embeds_after_repeat,
        1,
        "a fresh query embeds exactly once"
    );
    // Owned-result floor: the result Vec plus one owned key per hit.
    let floor = 1 + repeated.len() as u64;
    assert_eq!(
        repeat_blocks, floor,
        "a repeated query allocates only its owned result"
    );
    let model_floor = 1 + model_repeated.len() as u64;
    assert_eq!(
        model_repeat_blocks, model_floor,
        "a repeated potion query allocates only its owned result"
    );
    // A fresh query also stores its result and query text in the cache.
    assert!(
        miss_blocks <= 2 * floor + 1,
        "a fresh query allocates {miss_blocks} blocks, floor {floor}"
    );
    assert!(
        model_miss_blocks <= 2 * model_floor + 1,
        "a fresh potion query allocates {model_miss_blocks} blocks, floor {model_floor}"
    );
}
