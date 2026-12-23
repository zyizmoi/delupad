//! The cache is a hint: reuse when it matches, ignore when it does not.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::float_cmp,
    clippy::assert_is_empty,
    clippy::items_after_statements
)]

use delu_embed::HashingEmbedder;
use delu_graph::{
    CACHE_FORMAT, ExtractConfig, GraphCache, GraphData, Manifest, StemResolver, embed_notes,
    ingest, synthetic_vault,
};
use delu_ports::{MemoryVault, Vault, VaultPath};
use futures::executor::block_on;

#[test]
fn vectors_survive_a_round_trip_and_are_reused_without_embedding() {
    let v = synthetic_vault(40, 1);
    let r = StemResolver::new(v.notes.iter().map(|n| &n.key));
    let mut data = GraphData::default();
    let parsed = ingest(&v.notes, &r, &ExtractConfig::default(), 0, &mut data);
    let emb = HashingEmbedder::new(64);
    let first = embed_notes(&emb, &parsed, None);
    let store = MemoryVault::new();
    let cache = GraphCache::new(&store, "my vault/1");
    let m = Manifest {
        format: CACHE_FORMAT,
        model: "hash".into(),
        dim: 64,
    };
    block_on(cache.write_vectors(&m, &first)).unwrap();
    let back = block_on(cache.read_vectors(&m)).unwrap();
    assert_eq!(back.len(), first.len());
    let a = &first[3];
    let b = back.get(&a.key).unwrap();
    assert_eq!((a.hash, a.blocks.len()), (b.hash, b.blocks.len()));
    // A vector is made as the cache keeps it: read back it is the same numbers, so a first read and a read from the
    // cache build the same graph.
    assert_eq!(a.vector, b.vector, "the vector survives the cache exactly");
    // Unchanged notes are not embedded again: a failing embedder is never asked.
    struct Never;
    impl delu_embed::Embedder for Never {
        fn dim(&self) -> usize {
            64
        }
        fn embed(&self, _: &str) -> Vec<f32> {
            panic!("asked to embed a cached note")
        }
    }
    let again = embed_notes(&Never, &parsed, Some(&back));
    assert_eq!(again.len(), first.len());
}

#[test]
fn another_model_or_format_or_damage_is_a_miss_not_an_error() {
    let store = MemoryVault::new();
    let cache = GraphCache::new(&store, "v");
    let m = Manifest {
        format: CACHE_FORMAT,
        model: "a".into(),
        dim: 8,
    };
    let v = synthetic_vault(3, 1);
    let r = StemResolver::new(v.notes.iter().map(|n| &n.key));
    let cfg = ExtractConfig::default();
    let parsed = ingest(&v.notes, &r, &cfg, 0, &mut GraphData::default());
    let vectors = embed_notes(&HashingEmbedder::new(8), &parsed, None);
    block_on(cache.write_vectors(&m, &vectors)).unwrap();
    assert!(!block_on(cache.read_vectors(&m)).unwrap().is_empty());
    let other = Manifest {
        model: "b".into(),
        ..m.clone()
    };
    assert!(block_on(cache.read_vectors(&other)).unwrap().is_empty());
    block_on(store.write(&VaultPath::new("graph/v/vectors.bin").unwrap(), &[9, 9, 9])).unwrap();
    assert!(block_on(cache.read_vectors(&m)).unwrap().is_empty());
    block_on(store.write(
        &VaultPath::new("graph/v/layout.bin").unwrap(),
        &[1, 0, 0, 0, 200],
    ))
    .unwrap();
    assert!(block_on(cache.read_layout()).unwrap().is_empty());
    block_on(cache.clear()).unwrap();
    assert!(block_on(cache.manifest()).unwrap().is_none());
}

proptest::proptest! {
    /// The cache files are read by hand-written code: any damage to them is a miss or a different
    /// cache, never a panic.
    #[test]
    fn a_damaged_cache_file_never_panics(
        cut in proptest::prelude::any::<proptest::sample::Index>(),
        at in proptest::prelude::any::<proptest::sample::Index>(),
        junk in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..24),
    ) {
        let v = synthetic_vault(3, 1);
        let r = StemResolver::new(v.notes.iter().map(|n| &n.key));
        let parsed = ingest(&v.notes, &r, &ExtractConfig::default(), 0, &mut GraphData::default());
        let store = MemoryVault::new();
        let cache = GraphCache::new(&store, "v");
        let m = Manifest { format: CACHE_FORMAT, model: "hash".into(), dim: 16 };
        let vectors = embed_notes(&HashingEmbedder::new(16), &parsed, None);
        block_on(cache.write_vectors(&m, &vectors)).unwrap();
        let places: Vec<_> = v.notes.iter().map(|n| (n.key.clone(), [1.0, -2.5])).collect();
        block_on(cache.write_layout(&places)).unwrap();
        for file in ["graph/v/vectors.bin", "graph/v/layout.bin"] {
            let path = VaultPath::new(file).unwrap();
            let mut bytes = block_on(store.read(&path)).unwrap();
            bytes.truncate(cut.index(bytes.len() + 1));
            let at = at.index(bytes.len() + 1);
            let end = (at + junk.len()).min(bytes.len());
            bytes.splice(at..end, junk.iter().copied());
            block_on(store.write(&path, &bytes)).unwrap();
        }
        block_on(cache.read_vectors(&m)).unwrap();
        block_on(cache.read_layout()).unwrap();
        // The next build writes both again, and nothing of the damage is left.
        block_on(cache.write_vectors(&m, &vectors)).unwrap();
        block_on(cache.write_layout(&places)).unwrap();
        let back = block_on(cache.read_vectors(&m)).unwrap();
        proptest::prop_assert_eq!(back.len(), vectors.len());
        for n in &vectors {
            proptest::prop_assert_eq!(back.get(&n.key).map(|b| &b.vector), Some(&n.vector));
        }
        let back = block_on(cache.read_layout()).unwrap();
        proptest::prop_assert_eq!(back, places.into_iter().collect());
    }

    /// Where each note was put comes back to the bit.
    #[test]
    fn any_layout_reads_back(
        places in proptest::collection::hash_map(
            "[a-zé中 .]{0,8}[a-z]\\.md",
            proptest::prelude::any::<[u32; 2]>(),
            0..6,
        ),
    ) {
        let places: Vec<_> = places
            .into_iter()
            .filter_map(|(k, p)| Some((delu_graph::NoteKey::new(k).ok()?, p.map(f32::from_bits))))
            .collect();
        let store = MemoryVault::new();
        let cache = GraphCache::new(&store, "v");
        block_on(cache.write_layout(&places)).unwrap();
        let back = block_on(cache.read_layout()).unwrap();
        proptest::prop_assert_eq!(back.len(), places.len());
        for (k, p) in &places {
            proptest::prop_assert_eq!(back.get(k).map(|p| p.map(f32::to_bits)), Some(p.map(f32::to_bits)));
        }
    }
}

#[test]
fn layout_round_trips() {
    let store = MemoryVault::new();
    let cache = GraphCache::new(&store, "v");
    let k = delu_graph::NoteKey::new("a/b.md").unwrap();
    block_on(cache.write_layout(&[(k.clone(), [1.5, -2.0])])).unwrap();
    assert_eq!(
        block_on(cache.read_layout()).unwrap().get(&k),
        Some(&[1.5, -2.0])
    );
}
