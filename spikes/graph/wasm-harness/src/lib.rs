//! Tiny wasm-bindgen harness: one exported entry point per measurement. The engine is chosen by cargo
//! feature (`a` = relate, `b` = petgraph, none = baseline that only generates the dataset).
#![forbid(unsafe_code)]

use graph_common::{Dataset, chain_dataset};
#[cfg(any(feature = "a", feature = "b"))]
use graph_common::{Engine, RelKind, bench_engine};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance)]
    fn now() -> f64;
}

/// Linear memory in bytes right now (wasm memory only grows, so this is the peak).
#[wasm_bindgen]
pub fn memory_bytes() -> usize {
    #[cfg(target_arch = "wasm32")]
    {
        core::arch::wasm32::memory_size::<0>() * 65536
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
}

#[cfg(any(feature = "a", feature = "b"))]
fn bench<E: Engine>(n: u32, iters: usize) -> String {
    let ds = Dataset::generate(n, 42);
    match bench_engine::<E>(&ds, iters, &now) {
        Ok(r) => r.to_json(),
        Err(e) => format!("{{\"error\":\"{e}\"}}"),
    }
}

/// Full benchmark for the compiled-in engine; JSON.
#[wasm_bindgen]
pub fn run(n: u32, iters: u32) -> String {
    #[cfg(feature = "a")]
    {
        bench::<graph_a_relate::RelateEngine>(n, iters as usize)
    }
    #[cfg(all(feature = "b", not(feature = "a")))]
    {
        bench::<graph_b_petgraph::PetEngine>(n, iters as usize)
    }
    #[cfg(not(any(feature = "a", feature = "b")))]
    {
        let _ = iters; // the baseline only generates the dataset
        let ds = Dataset::generate(n, 42);
        format!(
            "{{\"engine\":\"baseline\",\"n\":{},\"edges\":{}}}",
            ds.notes.len(),
            ds.edges.len()
        )
    }
}

#[cfg(any(feature = "a", feature = "b"))]
fn chain_probe<E: Engine>(
    ds: &Dataset,
    load: impl Fn(&Dataset) -> Result<E, String>,
    n: u32,
) -> String {
    let e = match load(ds) {
        Ok(e) => e,
        Err(e) => return format!("load error: {e}"),
    };
    let path = e
        .shortest_path(0, n - 1, n + 50)
        .map(|p| p.map(|p| p.len()));
    let hood = e.neighbourhood(0, n, &[RelKind::LinksTo]).map(|v| v.len());
    format!("path={path:?} neighbourhood={hood:?}")
}

/// Stack probe: a single chain of `n` notes, path end to end and an `n`-hop neighbourhood.
#[wasm_bindgen]
pub fn chain(n: u32) -> String {
    let ds = chain_dataset(n);
    #[cfg(feature = "a")]
    {
        chain_probe(
            &ds,
            |d| graph_a_relate::RelateEngine::load_with(d, Some(2000)),
            n,
        )
    }
    #[cfg(all(feature = "b", not(feature = "a")))]
    {
        chain_probe(&ds, graph_b_petgraph::PetEngine::load, n)
    }
    #[cfg(not(any(feature = "a", feature = "b")))]
    {
        format!("baseline {}", ds.notes.len())
    }
}
