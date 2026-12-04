//! Shared model, deterministic data generator and bench driver for the graph engine spike.
//! No time, randomness, threads or filesystem: the clock is passed in, the RNG is a seeded xorshift.
#![forbid(unsafe_code)]

mod bench;
mod data;

pub use bench::{Report, bench_engine, median};
pub use data::{Dataset, EMBED_DIM, Edge, Note, NoteUpdate, RelKind, SimpleRng, chain_dataset};

/// Result type of the spike API (errors are plain strings: the point is the engine, not the error design).
pub type Res<T> = Result<T, String>;

/// The API both candidate engines implement.
pub trait Engine: Sized {
    /// Display name.
    const NAME: &'static str;
    /// Build the graph from a dataset.
    fn load(ds: &Dataset) -> Res<Self>;
    /// Ids (notes and tags) within `hops` of `id`, over edges of the given kinds in either direction,
    /// excluding `id` itself, sorted ascending.
    fn neighbourhood(&self, id: u32, hops: u32, rels: &[RelKind]) -> Res<Vec<u32>>;
    /// Shortest path (all edge kinds, undirected) as node ids from `from` to `to` inclusive, bounded at `max_hops`.
    fn shortest_path(&self, from: u32, to: u32, max_hops: u32) -> Res<Option<Vec<u32>>>;
    /// The `k` notes closest to `query` by cosine similarity, best first.
    fn top_k_similar(&self, query: &[f32], k: usize) -> Res<Vec<(u32, f32)>>;
    /// Full-text search over titles and bodies, best first.
    fn search(&self, query: &str, limit: usize) -> Res<Vec<u32>>;
    /// A note changed: replace its text, embedding and its outgoing LINKS_TO and SIMILAR_TO edges.
    fn update_note(&mut self, update: &NoteUpdate) -> Res<()>;
}
