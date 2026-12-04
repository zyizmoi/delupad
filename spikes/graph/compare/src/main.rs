//! `bench <a|b> <n> [iters]`: one engine, one dataset size, JSON on stdout (run in its own process for peak RSS).
use std::time::Instant;

use graph_a_relate::RelateEngine;
use graph_b_petgraph::PetEngine;
use graph_common::{Dataset, bench_engine};

#[expect(
    clippy::disallowed_methods,
    reason = "a native benchmark binary: it times itself, and is never built for wasm32"
)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let which = args.get(1).map_or("b", String::as_str);
    let n: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2000);
    let iters: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20);
    let ds = Dataset::generate(n, 42);
    let t0 = Instant::now();
    let now = move || t0.elapsed().as_secs_f64() * 1000.0;
    if which == "hops" {
        hops::<RelateEngine>(&ds);
        hops::<PetEngine>(&ds);
        return;
    }
    if which == "hold" {
        let _a = <RelateEngine as graph_common::Engine>::load(&ds).expect("load");
        let _b = <PetEngine as graph_common::Engine>::load(&ds).expect("load");
        std::thread::sleep(std::time::Duration::from_secs(4));
        return;
    }
    if which == "base" {
        println!("{{\"engine\":\"base\",\"n\":{}}}", ds.notes.len());
        return;
    }
    let r = if which == "a" {
        bench_engine::<RelateEngine>(&ds, iters, &now)
    } else {
        bench_engine::<PetEngine>(&ds, iters, &now)
    };
    match r {
        Ok(r) => println!("{}", r.to_json()),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

/// Neighbourhood latency by hop count (median of 9): Cypher enumerates paths, petgraph BFS visits nodes once.
#[expect(
    clippy::disallowed_methods,
    reason = "a native benchmark binary: it times itself, and is never built for wasm32"
)]
fn hops<E: graph_common::Engine>(ds: &Dataset) {
    let e = E::load(ds).expect("load");
    let rels = [
        graph_common::RelKind::LinksTo,
        graph_common::RelKind::SimilarTo,
        graph_common::RelKind::SameQuestion,
    ];
    for h in 1..=5 {
        let mut v = Vec::new();
        let mut size = 0;
        for i in 0..9u32 {
            let t = Instant::now();
            size = e
                .neighbourhood((i * 7919 + 13) % ds.notes.len() as u32, h, &rels)
                .map_or(0, |x| x.len());
            v.push(t.elapsed().as_secs_f64() * 1000.0);
            if v.last().is_some_and(|t| *t > 5000.0) {
                break;
            }
        }
        println!(
            "{} hops={h} median_ms={:.3} result_size_last={size}",
            E::NAME,
            graph_common::median(&mut v)
        );
    }
}
