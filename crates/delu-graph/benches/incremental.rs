//! One edit against a full similarity build: run with
//! `cargo bench -p delu-graph --bench incremental` (sizes as arguments, 2,000 and 15,000 by default).
//!
//! Prints the full build, the update after one edited note (best and worst of ten), the areas pass
//! that a big enough change would trigger, and the resident memory after each. Budgets (CONSTITUTION
//! Articles 2 and 4): one edit under 50 ms at 2,000 notes and under 500 ms at 15,000, release build.
#![allow(clippy::print_stdout, clippy::cast_precision_loss, clippy::unwrap_used)]
#![expect(
    clippy::disallowed_methods,
    reason = "a bench measures time; core code never does"
)]

use delu_embed::{Embedder, HashingEmbedder};
use delu_graph::{
    AreaConfig, EmbeddedNote, ExtractConfig, GraphData, NodeId, NoteSource, SimilarConfig,
    SimilarityBuilder, StemResolver, TextIndex, detect_areas, embed_notes, ingest, synthetic_vault,
};
use std::time::Instant;

fn rss_mb() -> f64 {
    let pid = std::process::id().to_string();
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map_or(f64::NAN, |kb| kb / 1024.0)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn embed_one(emb: HashingEmbedder, note: &NoteSource) -> EmbeddedNote {
    let resolver = StemResolver::new(std::iter::once(&note.key));
    let mut g = GraphData::default();
    let parsed = ingest(
        std::slice::from_ref(note),
        &resolver,
        &ExtractConfig::default(),
        0,
        &mut g,
    );
    embed_notes(&emb, &parsed, None).remove(0)
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![2_000, 15_000]
    } else {
        sizes
    };
    for n in sizes {
        let v = synthetic_vault(n, 7);
        let resolver = StemResolver::new(v.notes.iter().map(|x| &x.key));
        let mut data = GraphData::default();
        let parsed = ingest(&v.notes, &resolver, &ExtractConfig::default(), 0, &mut data);
        let emb = HashingEmbedder::new(384);
        let embedded = embed_notes(&emb, &parsed, None);
        let rows: Vec<(NodeId, EmbeddedNote)> =
            parsed.iter().map(|p| p.node).zip(embedded).collect();
        println!(
            "{n:>6} notes  resident before similar build   {:>8.1} MB",
            rss_mb()
        );
        let t = Instant::now();
        let mut index =
            SimilarityBuilder::new(rows.clone(), emb.dim(), SimilarConfig::default()).run();
        println!(
            "{n:>6} notes  full similar build              {:>8.1} ms",
            ms(t)
        );
        println!(
            "{n:>6} notes  resident after                  {:>8.1} MB",
            rss_mb()
        );
        let (mut best, mut worst, mut rescanned) = (f64::MAX, 0.0_f64, 0);
        for k in 0..10 {
            let i = (k * 197 + 13) % n;
            let donor = (i * 31 + 5) % n;
            let edited = NoteSource::new(
                v.notes[i].key.clone(),
                format!("{}\n\n{}", v.notes[i].text, v.notes[donor].text),
            );
            let t = Instant::now();
            let vector = embed_one(emb, &edited);
            let stats = index.update(vec![(rows[i].0, vector)], &|_, _| false);
            let took = ms(t);
            best = best.min(took);
            worst = worst.max(took);
            rescanned += stats.rescanned;
        }
        println!(
            "{n:>6} notes  one edit (embed + update)       best {best:>7.1} ms  worst {worst:>7.1} ms  (rescanned lists, mean {:.1})",
            rescanned as f64 / 10.0
        );
        let t = Instant::now();
        let areas = detect_areas(&data, &TextIndex::new(&v.notes), &AreaConfig::default());
        println!(
            "{n:>6} notes  areas + hubs (when churn is high) {:>7.1} ms  ({} areas)",
            ms(t),
            areas.areas.len()
        );
        println!(
            "{n:>6} notes  resident at the end             {:>8.1} MB\n",
            rss_mb()
        );
        // Idea re-anchoring for one edited 5 KB note (graph-idea-nodes slice 2): target < 1 ms.
        {
            use delu_graph::{extract_ideas, finish_drafts, idea_ref, match_idea_ids};
            let base = "The bill arrives monthly and it arrives whether the car moved or not at all today. ".repeat(18);
            let edited = base.replace("moved", "travelled");
            let doc = delu_md::parse(&base);
            let mut old_drafts = extract_ideas(&base, &doc);
            finish_drafts(&base, &mut old_drafts);
            let note_key = v.notes[0].key.clone();
            let old_refs: Vec<_> = old_drafts
                .iter()
                .map(|d| {
                    idea_ref(
                        &note_key,
                        delu_graph::IdeaId::derive(&note_key, d.hash, d.occurrence),
                        d,
                        &base,
                        "",
                    )
                })
                .collect();
            let doc2 = delu_md::parse(&edited);
            let mut new_drafts = extract_ideas(&edited, &doc2);
            finish_drafts(&edited, &mut new_drafts);
            let t = Instant::now();
            let (_ids, report) = match_idea_ids(&note_key, &old_refs, &edited, &new_drafts);
            println!(
                "{n:>6} notes  idea match, one 5 KB edit        {:>7.3} ms  (kept {}, split {}, merged {}, detached {})",
                ms(t),
                report.kept,
                report.split,
                report.merged,
                report.detached
            );
        }
    }
}
