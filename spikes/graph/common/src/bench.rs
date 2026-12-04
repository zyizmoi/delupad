//! Timing driver. The clock is injected (`now_ms`), so this also runs in wasm.
use crate::{Dataset, EMBED_DIM, Engine, RelKind};

/// Median of a slice of timings.
pub fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Milliseconds per operation: load once, the rest median of `iters`.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Engine name.
    pub engine: String,
    /// Note count.
    pub n: u32,
    /// Edge count.
    pub edges: usize,
    /// Load, ms (single run).
    pub load: f64,
    /// 2-hop neighbourhood over LINKS_TO|SIMILAR_TO|SAME_QUESTION, ms.
    pub neighbourhood: f64,
    /// Shortest path, ms.
    pub path: f64,
    /// Top-10 similar, ms.
    pub topk: f64,
    /// Full-text, two common words (hits most notes), ms.
    pub search: f64,
    /// Full-text, two rare words from one note, ms.
    pub search_rare: f64,
    /// Update one note, ms.
    pub update: f64,
    /// Agreement notes (empty when fine).
    pub notes: Vec<String>,
}

impl Report {
    /// One JSON object.
    pub fn to_json(&self) -> String {
        format!(
            "{{\"engine\":\"{}\",\"n\":{},\"edges\":{},\"load\":{:.3},\"neighbourhood\":{:.4},\"path\":{:.4},\"topk\":{:.4},\"search\":{:.4},\"search_rare\":{:.4},\"update\":{:.4},\"notes\":\"{}\"}}",
            self.engine,
            self.n,
            self.edges,
            self.load,
            self.neighbourhood,
            self.path,
            self.topk,
            self.search,
            self.search_rare,
            self.update,
            self.notes.join(";")
        )
    }
}

/// Run every operation `iters` times on varying inputs.
pub fn bench_engine<E: Engine>(
    ds: &Dataset,
    iters: usize,
    now_ms: &dyn Fn() -> f64,
) -> Result<Report, String> {
    let n = ds.notes.len() as u32;
    let mut r = Report {
        engine: E::NAME.into(),
        n,
        edges: ds.edges.len(),
        ..Report::default()
    };
    let t = now_ms();
    let mut e = E::load(ds)?;
    r.load = now_ms() - t;
    let rels = [RelKind::LinksTo, RelKind::SimilarTo, RelKind::SameQuestion];
    let ids: Vec<u32> = (0..iters as u32).map(|i| (i * 7919 + 13) % n).collect();
    let time = |f: &mut dyn FnMut(u32) -> Result<(), String>| -> Result<f64, String> {
        let mut v = Vec::with_capacity(iters);
        for &id in &ids {
            let t = now_ms();
            f(id)?;
            v.push(now_ms() - t);
        }
        Ok(median(&mut v))
    };
    let mut sink = 0usize;
    r.neighbourhood = time(&mut |id| {
        sink += e.neighbourhood(id, 2, &rels)?.len();
        Ok(())
    })?;
    r.path = time(&mut |id| {
        sink += e
            .shortest_path(id, (id + n / 2) % n, 12)?
            .map_or(0, |p| p.len());
        Ok(())
    })?;
    r.topk = time(&mut |id| {
        let q = &ds.notes[id as usize].embedding;
        debug_assert_eq!(q.len(), EMBED_DIM);
        sink += e.top_k_similar(q, 10)?.len();
        Ok(())
    })?;
    r.search = time(&mut |id| {
        let a = &ds.notes[id as usize].body;
        let q: Vec<&str> = a.split(' ').skip(3).take(2).collect();
        sink += e.search(&q.join(" "), 10)?.len();
        Ok(())
    })?;
    // Rare words: the two lowest document frequencies in the note, so the hit list is short.
    let mut df: std::collections::BTreeMap<&str, u32> = std::collections::BTreeMap::new();
    for n in &ds.notes {
        let mut w: Vec<&str> = n.body.split(' ').collect();
        w.sort_unstable();
        w.dedup();
        w.into_iter().for_each(|w| *df.entry(w).or_default() += 1);
    }
    r.search_rare = time(&mut |id| {
        let mut w: Vec<&str> = ds.notes[id as usize].body.split(' ').collect();
        w.sort_by_key(|w| (df.get(w).copied().unwrap_or(0), *w));
        w.dedup();
        sink += e.search(&w[..2].join(" "), 10)?.len();
        Ok(())
    })?;
    r.update = time(&mut |id| e.update_note(&ds.make_update(id, 99)))?;
    if sink == usize::MAX {
        r.notes.push("unreachable".into());
    }
    Ok(r)
}
