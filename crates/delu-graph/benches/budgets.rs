//! Budget benches (spec §9): run with `cargo bench -p delu-graph --bench budgets`.
//!
//! Prints one line per stage at 2,000 and 20,000 synthetic notes, with the native budget next to
//! the measurement. Not a test: timings depend on the machine. The embedder is a hashing
//! stand-in with 384 dimensions, so vector work costs what a real model's vectors cost.
#![allow(
    clippy::too_many_lines,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::unwrap_used
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a bench measures time; core code never does"
)]

use delu_embed::{Embedder, HashingEmbedder};
use delu_graph::{
    AreaConfig, Decisions, EdgeType, ExtractConfig, GraphData, GraphEngine, Layout, LayoutConfig,
    LayoutInput, LayoutProgress, NeighbourQuery, NodeId, NoteTexts, PathQuery, PetGraphEngine,
    SimilarConfig, SimilarityBuilder, StemResolver, TextIndex, detect_areas, embed_notes, ingest,
    synthetic_vault,
};
use std::time::Instant;

fn row(stage: &str, n: usize, ms: f64, budget_ms: f64) {
    let verdict = if ms <= budget_ms { "ok" } else { "OVER" };
    println!("{n:>6} notes  {stage:<28} {ms:>10.1} ms   budget {budget_ms:>8.0} ms  {verdict}");
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let out = f();
    (out, t.elapsed().as_secs_f64() * 1000.0)
}

/// The fastest of three runs: other work on the machine only ever makes a run slower.
fn best<T>(mut f: impl FnMut() -> T) -> (T, f64) {
    let (mut out, mut ms) = timed(&mut f);
    for _ in 0..2 {
        let (o, m) = timed(&mut f);
        if m < ms {
            (out, ms) = (o, m);
        }
    }
    (out, ms)
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![2_000, 20_000]
    } else {
        sizes
    };
    for n in sizes {
        let big = n >= 20_000;
        let v = synthetic_vault(n, 7);
        let resolver = StemResolver::new(v.notes.iter().map(|x| &x.key));
        let mut data = GraphData::default();
        let (parsed, ms) =
            timed(|| ingest(&v.notes, &resolver, &ExtractConfig::default(), 0, &mut data));
        // Links, tags, frontmatter keys: budget is 20 ms per 5,000 notes, plus parsing the Markdown.
        row(
            "parse + links/tags/keys",
            n,
            ms,
            if big { 4_000.0 } else { 800.0 },
        );
        println!(
            "         edges {}, notes {}",
            data.edge_count(),
            data.note_count()
        );
        // Idea extraction rides ingest above; report its yield and payload size (slice 1).
        let idea_count = data.idea_count();
        println!(
            "         ideas {}, {:.0} ideas/sec (in parse row), {} bytes per idea node",
            idea_count,
            idea_count as f64 / (ms / 1000.0).max(f64::MIN_POSITIVE),
            std::mem::size_of::<delu_graph::IdeaNode>()
        );

        let emb = HashingEmbedder::new(384);
        let (embedded, ms) = timed(|| embed_notes(&emb, &parsed, None));
        row("embed (hashing stand-in)", n, ms, f64::INFINITY);

        let notes: Vec<(NodeId, _)> = parsed
            .iter()
            .map(|p| p.node)
            .zip(embedded.iter().cloned())
            .collect();
        let (index, ms) =
            timed(|| SimilarityBuilder::new(notes, emb.dim(), SimilarConfig::default()).run());
        row("similar build", n, ms, if big { 90_000.0 } else { 1_000.0 });

        let (areas, ms) =
            best(|| detect_areas(&data, &TextIndex::new(&v.notes), &AreaConfig::default()));
        row("areas + labels", n, ms, if big { 400.0 } else { 100.0 });
        println!("         areas {}", areas.areas.len());

        let mut g2 = data.clone();
        index.add_edges(&mut g2, 0, &|_, _| String::new());
        // Idea-similar step (review B2/H4): sliced builder over int8 rows, evidence
        // only for kept pairs. Budget: a few seconds at 20k on the reference Mac.
        let texts = TextIndex::new(&v.notes);
        let (idea_added, ms) = timed(|| {
            let mut g3 = g2.clone();
            let added = delu_graph::add_idea_similar_edges(
                &mut g3,
                &embedded,
                &index,
                &SimilarConfig::default(),
                &|k| texts.text(k).map(str::to_owned),
                0,
            );
            (g3, added)
        });
        row("idea similar", n, ms, if big { 30_000.0 } else { 3_000.0 });
        let idea_rows: usize = embedded.iter().map(|e| e.ideas.len()).sum();
        println!(
            "         idea edges {}, idea rows {}, about {} KB of idea cache rows",
            idea_added.1,
            idea_rows,
            idea_rows * (emb.dim() + 16) / 1024
        );

        let engine = PetGraphEngine::new(g2.clone())
            .with_areas(areas)
            .with_similarity(index);

        let edges: Vec<(u32, u32, f32)> = g2
            .edges()
            .iter()
            .filter(|e| e.status.is_visible() && e.ty != EdgeType::Tagged)
            .filter(|e| g2.note(e.from).is_some() && g2.note(e.to).is_some())
            .map(|e| {
                (
                    u32::try_from(e.from.index()).unwrap_or(0),
                    u32::try_from(e.to.index()).unwrap_or(0),
                    e.weight.get(),
                )
            })
            .collect();
        let area_of: Vec<Option<u32>> = (0..g2.node_count())
            .map(|i| {
                engine
                    .area_of(
                        &v.notes
                            .get(i)
                            .map_or_else(|| v.notes[0].key.clone(), |x| x.key.clone()),
                    )
                    .map(|a| a.0)
            })
            .collect();
        let (layout, ms) = best(|| {
            let mut l = Layout::start(
                &LayoutInput {
                    n: g2.node_count(),
                    edges: &edges,
                    area_of: &area_of,
                    saved: &[],
                    seed: 1,
                },
                LayoutConfig::default(),
            );
            while l.step(8) != LayoutProgress::Settled {}
            l
        });
        row(
            "global layout (cold)",
            n,
            ms,
            if big { 6_000.0 } else { 1_500.0 },
        );
        println!("         ticks {}", layout.ticks());
        let saved: Vec<Option<[f32; 2]>> = layout.positions().iter().map(|p| Some(*p)).collect();
        let (_, ms) = best(|| {
            let mut w = Layout::start(
                &LayoutInput {
                    n: g2.node_count(),
                    edges: &edges,
                    area_of: &area_of,
                    saved: &saved,
                    seed: 1,
                },
                LayoutConfig::default(),
            );
            while w.step(8) != LayoutProgress::Settled {}
            w.ticks()
        });
        row(
            "layout (warm start)",
            n,
            ms,
            if big { 6_000.0 } else { 1_500.0 },
        );

        let keys: Vec<_> = v.notes.iter().map(|x| x.key.clone()).collect();
        let (_, ms) = best(|| {
            let mut found = 0;
            for i in 0..50 {
                let q = PathQuery::new(keys[i * 7 % n].clone(), keys[(i * 131 + 17) % n].clone());
                found += usize::from(engine.path(&q).unwrap().is_some());
            }
            found
        });
        row("path (mean of 50)", n, ms / 50.0, 10.0);
        let ((), ms) = timed(|| {
            for i in 0..200 {
                let mut q = NeighbourQuery::new(keys[i * 37 % n].clone());
                q.depth = 2;
                let _ = engine.neighbours(&q).unwrap();
            }
        });
        row("neighbours depth 2 (mean)", n, ms / 200.0, 5.0);
        let _ = Decisions::default();
        println!();
    }
}
