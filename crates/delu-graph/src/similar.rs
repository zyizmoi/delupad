//! Similar by meaning: note vectors, hubness correction, nearest neighbours and passage pairs.
//!
//! A note's vector is the mean of its prose-block vectors. Static embeddings put every note near
//! a common direction, so vectors are mean-centred and their top principal components removed
//! ("all-but-the-top"). Neighbours are then ranked by CSLS (a score that penalises notes that are
//! close to everything), and an edge is kept only when the two notes are in each other's nearest
//! neighbours, the corrected score is positive, the raw cosine is high enough, and neither note
//! already has its maximum number of similar edges.
use crate::vectors::{Int8Matrix, as_cached, dot_f32, quantise, quantise_into, unit};
use crate::{
    Edge, EdgeId, EdgeType, Evidence, GraphData, IdeaId, NodeId, NoteKey, Origin, ParsedNote,
    Similarity, Weight,
};
use delu_annot::Anchor;
use delu_embed::Embedder;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;

/// Settings for similar-by-meaning edges.
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarConfig {
    /// Nearest neighbours looked at per note, and the `k` of CSLS.
    pub k: usize,
    /// Most similar edges shown per note.
    pub per_note_cap: usize,
    /// Lowest raw cosine for an edge.
    pub min_cosine: f32,
    /// Lowest raw cosine for a passage query (`query_passages`, the panel's
    /// near-this-paragraph hits). A per-model calibration, not a universal
    /// constant: this default was measured on the shipped static model
    /// (potion-base-8M, the app's only downloadable embedder) — set it from
    /// measurements on any other model before trusting it there (review Low).
    /// Higher than the edge floor on purpose: a
    /// short query's vector sits near the middle of the space, so unrelated
    /// passages reach 0.4 raw cosine easily (measured on the static model,
    /// 15 Dec 2026: "The bus is ours." scored 0.51 against a bus passage and
    /// at most 0.23 against unrelated ones, while other short queries put
    /// unrelated passages at 0.39-0.44). At 0.50 the matches that remain are
    /// the near ones (0.51-0.71 measured); showing nothing beats noise.
    pub passage_min_cosine: f32,
    /// How many top principal components to remove.
    pub pcs_removed: usize,
    /// Seed for the power iteration that finds them.
    pub seed: u64,
    /// Notes in these folders are left out (the spec's default is `Journal`).
    pub ignore_folders: Vec<String>,
}

impl Default for SimilarConfig {
    fn default() -> Self {
        Self {
            k: 10,
            per_note_cap: 5,
            min_cosine: 0.4,
            passage_min_cosine: 0.5,
            pcs_removed: 2,
            seed: 0x5EED_1DEA,
            ignore_folders: vec!["Journal".to_owned()],
        }
    }
}

/// How notes are ranked against each other. The three modes exist so evals can show what
/// each correction buys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RankMode {
    /// Cosine of the raw unit vectors.
    Raw,
    /// Cosine after centring and removing the top components.
    Centred,
    /// CSLS on the centred vectors: `2·cos − rᵢ − rⱼ`.
    Csls,
}

/// One prose block of a note as a vector.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedBlock {
    /// Block index in the note.
    pub block: u32,
    /// Byte range in the note text.
    pub bytes: Range<usize>,
    /// Quantised unit vector.
    pub row: Vec<i8>,
    /// Scale of the quantised vector.
    pub scale: f32,
}

/// One idea of a note as a vector: the idea-level row beside the block rows.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedIdea {
    /// Hash of the idea's normalised plain text.
    pub hash: u64,
    /// Byte range of the idea in the note text.
    pub bytes: Range<usize>,
    /// Quantised unit vector.
    pub row: Vec<i8>,
    /// Scale of the quantised vector.
    pub scale: f32,
}

/// A note's vectors.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedNote {
    /// The note.
    pub key: NoteKey,
    /// Hash of the note text the vectors were made from.
    pub hash: u64,
    /// Mean of the block vectors, unit length. Empty if the note has no prose.
    pub vector: Vec<f32>,
    /// The blocks.
    pub blocks: Vec<EmbeddedBlock>,
    /// The ideas.
    pub ideas: Vec<EmbeddedIdea>,
}

/// Embeds the prose blocks of every note. A note whose text hash matches one in `reuse` is not
/// embedded again.
///
/// ```
/// use delu_embed::HashingEmbedder;
/// use delu_graph::{ExtractConfig, GraphData, NoteKey, NoteSource, StemResolver, embed_notes, ingest};
///
/// let notes = vec![NoteSource::new(NoteKey::new("a.md")?, "# A\n\nRent caps reduce housing supply in cities.\n")];
/// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
/// let mut g = GraphData::default();
/// let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
/// let embedded = embed_notes(&HashingEmbedder::new(64), &parsed, None);
/// assert_eq!(embedded[0].blocks.len(), 1);
/// assert_eq!(embedded[0].vector.len(), 64);
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
pub fn embed_notes(
    embedder: &dyn Embedder,
    parsed: &[ParsedNote],
    reuse: Option<&HashMap<NoteKey, EmbeddedNote>>,
) -> Vec<EmbeddedNote> {
    let dim = embedder.dim();
    parsed
        .iter()
        .map(|p| {
            if let Some(old) = reuse.and_then(|r| r.get(&p.key))
                && old.hash == p.hash
            {
                return old.clone();
            }
            let mut sum = vec![0.0_f32; dim];
            let mut blocks = Vec::new();
            for passage in &p.passages {
                let mut v = embedder.embed(&passage.text);
                if v.len() != dim || !unit(&mut v) {
                    continue;
                }
                for (s, x) in sum.iter_mut().zip(&v) {
                    *s += x;
                }
                let (row, scale) = quantise(&v);
                blocks.push(EmbeddedBlock {
                    block: passage.block,
                    bytes: passage.bytes.clone(),
                    row,
                    scale,
                });
            }
            let mut idea_sum = vec![0.0_f32; dim];
            let mut ideas = Vec::new();
            for draft in &p.ideas {
                if draft.text.trim().is_empty() {
                    continue;
                }
                let mut v = embedder.embed(&draft.text);
                if v.len() != dim || !unit(&mut v) {
                    continue;
                }
                for (s, x) in idea_sum.iter_mut().zip(&v) {
                    *s += x;
                }
                let (row, scale) = quantise(&v);
                ideas.push(EmbeddedIdea {
                    hash: draft.hash,
                    bytes: draft.bytes.clone(),
                    row,
                    scale,
                });
            }
            // The note vector is the mean of its idea vectors when it has ideas (spec 4.5),
            // else of its block vectors. As the cache will give it back (int8 and a scale),
            // so a first read and a read from the cache agree.
            let picked = if ideas.is_empty() {
                &mut sum
            } else {
                &mut idea_sum
            };
            let vector = if unit(picked) {
                as_cached(picked)
            } else {
                Vec::new()
            };
            EmbeddedNote {
                key: p.key.clone(),
                hash: p.hash,
                vector,
                blocks,
                ideas,
            }
        })
        .collect()
}

/// One idea row's kept metadata (no text, no f32 vector: the int8 matrix holds the row).
struct IdeaMeta {
    note: usize,
    inode: NodeId,
    id: IdeaId,
    hash: u64,
    bytes: Range<u32>,
}

/// Candidates kept per idea row while scoring (review B2: bounded, not every pair).
const IDEA_CANDIDATES: usize = 12;

/// Builds idea-level `SimilarTo` edges in slices (graph-idea-nodes 4.5, review B2):
/// rows are scored on their int8 vectors against gated rows only (the same note and
/// note-neighbour notes), keeping a bounded top candidate list per row; evidence is
/// built only for kept pairs at [`finish`](Self::finish). Step it like
/// [`SimilarityBuilder`], bounded work per call — nothing runs to completion in one
/// web frame.
pub struct IdeaSimilarityBuilder {
    matrix: Int8Matrix,
    meta: Vec<IdeaMeta>,
    rows_by_note: Vec<Vec<usize>>,
    gate: Vec<Vec<usize>>,
    cand: Vec<Vec<(u32, f32)>>,
    cursor: usize,
    min_cosine: f32,
    keys: Vec<NoteKey>,
    touching: Option<std::collections::HashSet<usize>>,
    r: Vec<f32>,
    known_r: std::collections::HashMap<IdeaId, f32>,
}

impl IdeaSimilarityBuilder {
    /// Prepares the rows from `embedded` against the idea nodes `data` holds, gated by
    /// `index`'s note neighbour lists. Notes in ignored folders are left out.
    #[must_use]
    pub fn new(
        data: &GraphData,
        embedded: &[EmbeddedNote],
        index: &SimilarityIndex,
        cfg: &SimilarConfig,
        known_r: std::collections::HashMap<IdeaId, f32>,
    ) -> Self {
        let ignored = |key: &NoteKey| cfg.ignore_folders.iter().any(|f| key.path().is_within(f));
        let dim = embedded
            .iter()
            .flat_map(|e| e.ideas.iter())
            .map(|i| i.row.len())
            .next()
            .unwrap_or(0);
        let mut matrix = Int8Matrix::new(dim);
        let mut meta: Vec<IdeaMeta> = Vec::new();
        let mut rows_by_note: Vec<Vec<usize>> = Vec::with_capacity(embedded.len());
        for (ni, emb) in embedded.iter().enumerate() {
            let mut mine = Vec::new();
            if !ignored(&emb.key)
                && let Some(note_node) = data.note_id(&emb.key)
            {
                for idea in &emb.ideas {
                    let Ok(bs) = u32::try_from(idea.bytes.start) else {
                        continue;
                    };
                    let Ok(be) = u32::try_from(idea.bytes.end) else {
                        continue;
                    };
                    let Some((inode, node)) = data
                        .ideas_of(note_node)
                        .find(|(_, i)| i.bytes == (bs..be) && i.hash == idea.hash)
                    else {
                        continue;
                    };
                    mine.push(meta.len());
                    matrix.push_raw(&idea.row, idea.scale);
                    meta.push(IdeaMeta {
                        note: ni,
                        inode,
                        id: node.id.clone(),
                        hash: idea.hash,
                        bytes: bs..be,
                    });
                }
            }
            rows_by_note.push(mine);
        }
        let key_to_idx: HashMap<&NoteKey, usize> = embedded
            .iter()
            .enumerate()
            .map(|(i, e)| (&e.key, i))
            .collect();
        let included: std::collections::HashSet<usize> = rows_by_note
            .iter()
            .enumerate()
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(i, _)| i)
            .collect();
        let mut gate: Vec<Vec<usize>> = Vec::with_capacity(embedded.len());
        for (ni, emb) in embedded.iter().enumerate() {
            let mut gated: Vec<usize> = vec![ni];
            if let Some(note_node) = data.note_id(&emb.key) {
                for (other, _) in index.neighbours(note_node) {
                    if let Some(onode) = data.note(other)
                        && let Some(&oi) = key_to_idx.get(&onode.key)
                        && oi != ni
                    {
                        gated.push(oi);
                    }
                }
            }
            gated.retain(|g| included.contains(g));
            gated.sort_unstable();
            gated.dedup();
            gate.push(gated);
        }
        let cand = vec![Vec::new(); meta.len()];
        let r = vec![0.0; meta.len()];
        Self {
            matrix,
            meta,
            rows_by_note,
            gate,
            cand,
            cursor: 0,
            min_cosine: cfg.min_cosine,
            keys: embedded.iter().map(|e| e.key.clone()).collect(),
            touching: None,
            r,
            known_r,
        }
    }

    /// Keeps only pairs touching one of these embedded-note indexes (an incremental
    /// update: pairs between two unedited neighbours keep the edges they already have,
    /// exactly as a full build left them — review M3).
    #[must_use]
    pub fn only_pairs_touching(mut self, notes: &[usize]) -> Self {
        self.touching = Some(notes.iter().copied().collect());
        self
    }

    /// The scored hubness `r` per idea id, to carry into the next build/update.
    #[must_use]
    pub fn r_by_idea(&self) -> HashMap<IdeaId, f32> {
        self.meta
            .iter()
            .zip(&self.r)
            .map(|(m, r)| (m.id.clone(), *r))
            .collect()
    }

    /// Scores the candidates of the next `rows` idea rows. Call again until Done,
    /// then [`finish`](Self::finish).
    pub fn step(&mut self, rows: usize) -> Progress {
        let total = self.meta.len();
        let mut done = self.cursor;
        let mut work = 0usize;
        while done < total && work < rows {
            if self.matrix.has(done) {
                let note = self.meta[done].note;
                let mut scored: Vec<(u32, f32)> = Vec::new();
                let mut all: Vec<f32> = Vec::new();
                for &g in &self.gate[note] {
                    for &j in &self.rows_by_note[g] {
                        if j == done {
                            continue;
                        }
                        let c = self.matrix.cos(done, j);
                        all.push(c);
                        if c >= self.min_cosine {
                            scored.push((u32::try_from(j).unwrap_or(u32::MAX), c));
                        }
                    }
                }
                // Hubness r_i: mean cosine to the ten nearest gated candidates (all of
                // them, not only those above the cosine floor — otherwise a row whose
                // only candidate passes would correct to zero and never edge).
                {
                    let mut top: Vec<f32> = all;
                    top.sort_by(|x, y| y.total_cmp(x));
                    let take = top.len().min(10);
                    let mean = if take == 0 {
                        0.0
                    } else {
                        top[..take].iter().sum::<f32>() / take as f32
                    };
                    if let Some(slot) = self.r.get_mut(done) {
                        *slot = mean;
                    }
                    if let Some(known) =
                        self.known_r.get(&self.meta[done].id).copied().filter(|_| {
                            self.touching
                                .as_ref()
                                .is_some_and(|t| !t.contains(&self.meta[done].note))
                        })
                        && let Some(slot) = self.r.get_mut(done)
                    {
                        *slot = known;
                    }
                }
                scored.sort_by(|x, y| {
                    y.1.total_cmp(&x.1)
                        .then_with(|| self.meta[x.0 as usize].id.cmp(&self.meta[y.0 as usize].id))
                });
                scored.truncate(IDEA_CANDIDATES);
                if let Some(slot) = self.cand.get_mut(done) {
                    *slot = scored;
                }
                work += 1;
            }
            done += 1;
        }
        self.cursor = done;
        if done >= total {
            Progress::Done
        } else {
            Progress::More { done, total }
        }
    }

    /// Runs every remaining step, then adds the edges.
    pub fn run(
        mut self,
        data: &mut GraphData,
        text_of: &dyn Fn(&NoteKey) -> Option<String>,
        now: i64,
    ) -> usize {
        while self.step(256) != Progress::Done {}
        self.finish(data, text_of, now)
    }

    /// Picks the kept pairs (mutual best by corrected score, positive correction, a
    /// place in each idea's top three), builds their evidence, adds the edges (and the
    /// note-level rollup evidence), and returns how many idea edges were added.
    pub fn finish(
        self,
        data: &mut GraphData,
        text_of: &dyn Fn(&NoteKey) -> Option<String>,
        now: i64,
    ) -> usize {
        use std::collections::{BTreeMap, BTreeSet};
        // Hubness r was scored per row in `step` over all gated candidates.
        let r = &self.r;
        let corrected = |a: usize, b: usize, c: f32| 2.0 * c - r[a] - r[b];
        let mut best: Vec<Option<usize>> = vec![None; self.meta.len()];
        let mut top3: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); self.meta.len()];
        for (i, l) in self.cand.iter().enumerate() {
            let mut ranked: Vec<(usize, f32, f32)> = l
                .iter()
                .map(|&(j, c)| {
                    let j = j as usize;
                    (j, c, corrected(i, j, c))
                })
                .filter(|&(_, c, corr)| c >= self.min_cosine && corr > 0.0)
                .collect();
            ranked.sort_by(|x, y| {
                y.2.total_cmp(&x.2)
                    .then_with(|| self.meta[x.0].id.cmp(&self.meta[y.0].id))
            });
            if let Some(&(j, _, _)) = ranked.first() {
                best[i] = Some(j);
            }
            top3[i] = ranked.iter().take(3).map(|&(j, _, _)| j).collect();
        }
        let mut kept: Vec<(usize, usize, f32, f32)> = Vec::new();
        for (a, l) in self.cand.iter().enumerate() {
            for &(bj, c) in l {
                let b = bj as usize;
                if a >= b || best[a] != Some(b) || best[b] != Some(a) {
                    continue;
                }
                if !top3[a].contains(&b) || !top3[b].contains(&a) {
                    continue;
                }
                let corr = corrected(a, b, c);
                let touching_ok = self.touching.as_ref().is_none_or(|t| {
                    t.contains(&self.meta[a].note) || t.contains(&self.meta[b].note)
                });
                if c >= self.min_cosine && corr > 0.0 && touching_ok {
                    kept.push((a, b, c, corr));
                }
            }
        }
        kept.sort_by(|x, y| {
            let (x1, x2) = (self.meta[x.0].id.as_str(), self.meta[x.1].id.as_str());
            let (y1, y2) = (self.meta[y.0].id.as_str(), self.meta[y.1].id.as_str());
            let (xlo, xhi) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
            let (ylo, yhi) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
            xlo.cmp(ylo).then(xhi.cmp(yhi))
        });
        // Evidence only for kept pairs, each note parsed once.
        let mut parsed: HashMap<NoteKey, Option<(String, delu_md::Document)>> = HashMap::new();
        let evidence_of = |row: usize,
                           parsed: &mut HashMap<NoteKey, Option<(String, delu_md::Document)>>|
         -> Option<Evidence> {
            let m = &self.meta[row];
            let key = &self.keys[m.note];
            let entry = parsed.entry(key.clone()).or_insert_with(|| {
                text_of(key).map(|t| {
                    let doc = delu_md::parse(&t);
                    (t, doc)
                })
            });
            let (text, doc) = entry.as_ref()?;
            let cs = text
                .get(..m.bytes.start as usize)
                .map_or(0, |t| t.chars().count());
            let ce = cs
                + text
                    .get(m.bytes.start as usize..m.bytes.end as usize)
                    .map_or(0, |t| t.chars().count());
            let block = doc
                .block_at(m.bytes.start as usize)
                .and_then(|b| u32::try_from(b).ok())
                .unwrap_or(0);
            Some(Evidence {
                note: key.clone(),
                block,
                anchor: Anchor::from_range(text, cs, ce),
                cut: false,
            })
        };
        let mut added = 0usize;
        let mut rollup: BTreeMap<(NoteKey, NoteKey), (f32, Evidence, Evidence)> = BTreeMap::new();
        for (a, b, c, corr) in kept {
            let (Some(ea), Some(eb)) = (evidence_of(a, &mut parsed), evidence_of(b, &mut parsed))
            else {
                continue;
            };
            let (ka, kb) = (
                self.keys[self.meta[a].note].as_str().to_owned(),
                self.keys[self.meta[b].note].as_str().to_owned(),
            );
            let (ia, ib) = (self.meta[a].id.as_str(), self.meta[b].id.as_str());
            let pair_key = if ia <= ib {
                format!("{ia}:{ib}")
            } else {
                format!("{ib}:{ia}")
            };
            let mut e = Edge::new(
                EdgeType::SimilarTo,
                self.meta[a].inode,
                self.meta[b].inode,
                Origin::Computed,
                EdgeId::derive(EdgeType::SimilarTo, &ka, &kb, &pair_key),
            );
            e.weight = Weight::new(c.clamp(0.0, 1.0));
            e.similarity = Some(Similarity {
                cosine: c,
                csls: corr,
                mutual: true,
            });
            e.basis = format!("{:016x}{:016x}", self.meta[a].hash, self.meta[b].hash);
            e.at = now;
            e.evidence = vec![ea.clone(), eb.clone()];
            added += usize::from(data.add_edge(e));
            if self.meta[a].note != self.meta[b].note {
                let (nka, nkb) = (
                    self.keys[self.meta[a].note].clone(),
                    self.keys[self.meta[b].note].clone(),
                );
                let key = (nka.clone().min(nkb.clone()), nkb.max(nka));
                let entry = rollup
                    .entry(key)
                    .or_insert_with(|| (c, ea.clone(), eb.clone()));
                if c > entry.0 {
                    *entry = (c, ea, eb);
                }
            }
        }
        for ((ka, kb), (_, ea, eb)) in rollup {
            let id = EdgeId::derive(EdgeType::SimilarTo, ka.as_str(), kb.as_str(), "");
            if let Some(e) = data.edge_mut(&id)
                && e.evidence.is_empty()
            {
                e.evidence = vec![ea, eb];
            }
        }
        added
    }
}

/// Adds idea-level `SimilarTo` edges in one call (see [`IdeaSimilarityBuilder`] for the
/// sliced form): gated by the note neighbour lists in `index`, mutual best by corrected
/// score, raw cosine and top-three caps, note rollup evidence. Returns how many were added.
pub fn add_idea_similar_edges(
    data: &mut GraphData,
    embedded: &[EmbeddedNote],
    index: &SimilarityIndex,
    cfg: &SimilarConfig,
    text_of: &dyn Fn(&NoteKey) -> Option<String>,
    now: i64,
) -> usize {
    IdeaSimilarityBuilder::new(data, embedded, index, cfg, HashMap::new()).run(data, text_of, now)
}

/// The centring that removes the shared direction of a vault's note vectors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Centring {
    /// Mean of the note vectors.
    pub mean: Vec<f32>,
    /// The removed principal components, unit length, most important first.
    pub components: Vec<Vec<f32>>,
}

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

impl Centring {
    /// Fits the mean and the top `n_pc` components of `vectors` (rows of length `dim`),
    /// looking at no more than about 4,096 evenly spaced rows. Deterministic for a given `seed`.
    #[must_use]
    pub fn fit(vectors: &[&[f32]], dim: usize, n_pc: usize, seed: u64) -> Self {
        let n = vectors.len();
        let stride = (n / 4096).max(1);
        let sample: Vec<&[f32]> = vectors.iter().step_by(stride).copied().collect();
        let m = sample.len().max(1) as f32;
        let mut mean = vec![0.0_f32; dim];
        for v in &sample {
            for (a, x) in mean.iter_mut().zip(*v) {
                *a += x / m;
            }
        }
        let centred: Vec<Vec<f32>> = sample
            .iter()
            .map(|v| v.iter().zip(&mean).map(|(x, a)| x - a).collect())
            .collect();
        let mut rng = XorShift(seed | 1);
        let mut components: Vec<Vec<f32>> = Vec::new();
        for _ in 0..n_pc {
            #[allow(clippy::cast_precision_loss)]
            // Reason: the low 16 bits of the random number are exact in f32.
            let mut v: Vec<f32> = (0..dim)
                .map(|_| (rng.next() & 0xFFFF) as f32 / 65_535.0 - 0.5)
                .collect();
            if !unit(&mut v) {
                break;
            }
            for _ in 0..30 {
                let mut next = vec![0.0_f32; dim];
                for row in &centred {
                    let d = dot_f32(row, &v);
                    for (a, x) in next.iter_mut().zip(row) {
                        *a += d * x;
                    }
                }
                for c in &components {
                    let d = dot_f32(&next, c);
                    for (a, x) in next.iter_mut().zip(c) {
                        *a -= d * x;
                    }
                }
                if !unit(&mut next) {
                    break;
                }
                v = next;
            }
            components.push(v);
        }
        Self { mean, components }
    }

    /// Centres `v` and removes the components; `None` if nothing is left.
    #[must_use]
    pub fn apply(&self, v: &[f32]) -> Option<Vec<f32>> {
        if v.len() != self.mean.len() {
            return None;
        }
        let mut c: Vec<f32> = v.iter().zip(&self.mean).map(|(x, m)| x - m).collect();
        for p in &self.components {
            let d = dot_f32(&c, p);
            for (a, x) in c.iter_mut().zip(p) {
                *a -= d * x;
            }
        }
        unit(&mut c).then_some(c)
    }
}

/// How far a build has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Progress {
    /// More rows to do.
    More {
        /// Rows done.
        done: usize,
        /// Rows in all.
        total: usize,
    },
    /// Finished.
    Done,
}

/// A similar edge before it becomes an [`Edge`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimilarPair {
    /// Lower node.
    pub a: NodeId,
    /// Higher node.
    pub b: NodeId,
    /// Raw cosine.
    pub cosine: f32,
    /// CSLS score on the centred vectors.
    pub csls: f32,
}

/// The best matching blocks of two notes.
#[derive(Debug, Clone, PartialEq)]
pub struct PassagePair {
    /// Block index in the first note.
    pub a_block: u32,
    /// Byte range in the first note.
    pub a_bytes: Range<usize>,
    /// Block index in the second note.
    pub b_block: u32,
    /// Byte range in the second note.
    pub b_bytes: Range<usize>,
    /// Cosine of the two blocks.
    pub score: f32,
}

/// One passage a live query found: where it is, never its text. Turn `bytes` into a quote
/// with [`passage_evidence`] against the note's current text (check the block's byte range
/// still matches the text first; the index can lag an edit).
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarPassage {
    /// The note the passage is in.
    pub key: NoteKey,
    /// Index of the block in that note.
    pub block: u32,
    /// Byte range of the block in that note's text.
    pub bytes: Range<usize>,
    /// Cosine of the query and the block, at or above the config's
    /// `passage_min_cosine`.
    pub score: f32,
}

/// Builds a [`SimilarityIndex`] a few rows at a time, so a single-threaded app can run it
/// from idle frames. The nearest-neighbour scan is the cost: 4 ms a row at 20,000 notes.
#[derive(Debug)]
pub struct SimilarityBuilder {
    cfg: SimilarConfig,
    nodes: Vec<NodeId>,
    keys: Vec<NoteKey>,
    raw: Int8Matrix,
    centred: Int8Matrix,
    blocks: Int8Matrix,
    block_meta: Vec<(u32, Range<usize>)>,
    block_owner: Vec<u32>,
    block_span: Vec<Range<u32>>,
    centring: Centring,
    knn: Vec<Vec<(u32, f32)>>,
    cursor: usize,
    dim: usize,
    fitted_over: usize,
}

impl SimilarityBuilder {
    /// Starts a build over `notes` (each with its node), vectors of length `dim`.
    #[must_use]
    pub fn new(notes: Vec<(NodeId, EmbeddedNote)>, dim: usize, cfg: SimilarConfig) -> Self {
        Self::start(notes, dim, cfg, None)
    }

    /// Like [`new`](Self::new) but with a centring that was fitted before (the one an index
    /// that has been updated in place still uses), so the two can be compared.
    #[must_use]
    pub fn with_centring(
        notes: Vec<(NodeId, EmbeddedNote)>,
        dim: usize,
        cfg: SimilarConfig,
        centring: Centring,
    ) -> Self {
        Self::start(notes, dim, cfg, Some(centring))
    }

    fn start(
        notes: Vec<(NodeId, EmbeddedNote)>,
        dim: usize,
        cfg: SimilarConfig,
        fitted: Option<Centring>,
    ) -> Self {
        let usable: Vec<bool> = notes
            .iter()
            .map(|(_, n)| {
                n.vector.len() == dim
                    && !cfg.ignore_folders.iter().any(|f| n.key.path().is_within(f))
            })
            .collect();
        let vecs: Vec<&[f32]> = notes
            .iter()
            .zip(&usable)
            .filter(|(_, u)| **u)
            .map(|((_, n), _)| n.vector.as_slice())
            .collect();
        let fitted_over = vecs.len();
        let centring =
            fitted.unwrap_or_else(|| Centring::fit(&vecs, dim, cfg.pcs_removed, cfg.seed));
        let mut raw = Int8Matrix::new(dim);
        let mut centred = Int8Matrix::new(dim);
        let mut blocks = Int8Matrix::new(dim);
        let mut block_meta = Vec::new();
        let mut block_owner: Vec<u32> = Vec::new();
        let mut block_span = Vec::with_capacity(notes.len());
        let mut nodes = Vec::with_capacity(notes.len());
        let mut keys = Vec::with_capacity(notes.len());
        for (owner, ((node, n), ok)) in notes.into_iter().zip(usable).enumerate() {
            nodes.push(node);
            keys.push(n.key.clone());
            if ok {
                raw.push(&n.vector);
                match centring.apply(&n.vector) {
                    Some(c) => centred.push(&c),
                    None => centred.push(&[]),
                };
            } else {
                raw.push(&[]);
                centred.push(&[]);
            }
            let start = u32::try_from(block_meta.len()).unwrap_or(u32::MAX);
            for b in n.blocks {
                blocks.push_raw(&b.row, b.scale);
                block_meta.push((b.block, b.bytes));
                block_owner.push(u32::try_from(owner).unwrap_or(u32::MAX));
            }
            block_span.push(start..u32::try_from(block_meta.len()).unwrap_or(u32::MAX));
        }
        let knn = vec![Vec::new(); nodes.len()];
        Self {
            cfg,
            nodes,
            keys,
            raw,
            centred,
            blocks,
            block_meta,
            block_owner,
            block_span,
            centring,
            knn,
            cursor: 0,
            dim,
            fitted_over,
        }
    }

    /// Finds the neighbours of the next `rows` notes. Call again until it returns
    /// [`Progress::Done`], then [`finish`].
    pub fn step(&mut self, rows: usize) -> Progress {
        let total = self.nodes.len();
        let mut done = self.cursor;
        let mut work = 0;
        while done < total && work < rows {
            if self.centred.has(done) {
                let list = self.centred.top_k(done, self.cfg.k);
                if let Some(slot) = self.knn.get_mut(done) {
                    *slot = list;
                }
                work += 1;
            }
            done += 1;
        }
        self.cursor = done;
        if done >= total {
            Progress::Done
        } else {
            Progress::More { done, total }
        }
    }

    /// Runs every remaining step.
    #[must_use]
    pub fn run(mut self) -> SimilarityIndex {
        while self.step(256) != Progress::Done {}
        self.finish()
    }

    /// Runs every remaining step, then picks edges that are not in `skip`.
    #[must_use]
    pub fn run_skipping(mut self, skip: &dyn Fn(NodeId, NodeId) -> bool) -> SimilarityIndex {
        while self.step(256) != Progress::Done {}
        self.finish_skipping(skip)
    }

    /// Picks the edges from the neighbour lists found so far.
    #[must_use]
    pub fn finish(self) -> SimilarityIndex {
        self.finish_skipping(&|_, _| false)
    }

    /// Like [`finish`](Self::finish), but pairs for which `skip` is true (dismissed ones) never
    /// take one of a note's edge slots.
    #[must_use]
    pub fn finish_skipping(self, skip: &dyn Fn(NodeId, NodeId) -> bool) -> SimilarityIndex {
        let (r, edges) = select(&self.nodes, &self.knn, &self.raw, &self.cfg, skip);
        let node_row = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, i))
            .collect();
        let key_row = self
            .keys
            .iter()
            .enumerate()
            .map(|(i, key)| (key.clone(), i))
            .collect();
        SimilarityIndex {
            nodes: self.nodes,
            keys: self.keys,
            node_row,
            raw: self.raw,
            centred: self.centred,
            blocks: self.blocks,
            block_meta: self.block_meta,
            block_owner: self.block_owner,
            key_row,
            block_span: self.block_span,
            centring: self.centring,
            knn: self.knn,
            r,
            edges,
            cfg: self.cfg,
            dim: self.dim,
            fitted_over: self.fitted_over,
            edits: 0,
            live_cache: LiveCacheCell(Mutex::new(LiveCache::default())),
        }
    }
}

/// Ranks neighbour lists into edges: mutual, CSLS above zero, cosine high enough, not skipped,
/// and at most `per_note_cap` per note, best first. Also returns each note's mean neighbour score.
fn select(
    nodes: &[NodeId],
    knn: &[Vec<(u32, f32)>],
    raw: &Int8Matrix,
    cfg: &SimilarConfig,
    skip: &dyn Fn(NodeId, NodeId) -> bool,
) -> (Vec<f32>, Vec<SimilarPair>) {
    let n = nodes.len();
    let r: Vec<f32> = knn
        .iter()
        .map(|l| {
            if l.is_empty() {
                0.0
            } else {
                l.iter().map(|(_, s)| *s).sum::<f32>() / l.len() as f32
            }
        })
        .collect();
    let mut candidates: Vec<(usize, usize, f32, f32)> = Vec::new();
    for (i, list) in knn.iter().enumerate() {
        for (j, c) in list {
            let j = *j as usize;
            if j <= i {
                continue;
            }
            let mutual = knn
                .get(j)
                .is_some_and(|l| l.iter().any(|(x, _)| *x as usize == i));
            if !mutual {
                continue;
            }
            let csls =
                2.0 * c - r.get(i).copied().unwrap_or(0.0) - r.get(j).copied().unwrap_or(0.0);
            let cosine = raw.cos(i, j);
            let hidden = match (nodes.get(i), nodes.get(j)) {
                (Some(a), Some(b)) => skip(*a, *b),
                _ => true,
            };
            if csls > 0.0 && cosine >= cfg.min_cosine && !hidden {
                candidates.push((i, j, cosine, csls));
            }
        }
    }
    candidates.sort_by(|x, y| y.3.total_cmp(&x.3).then(x.0.cmp(&y.0)).then(x.1.cmp(&y.1)));
    let mut used = vec![0_usize; n];
    let mut edges = Vec::new();
    for (i, j, cosine, csls) in candidates {
        let (ui, uj) = (
            used.get(i).copied().unwrap_or(0),
            used.get(j).copied().unwrap_or(0),
        );
        if ui >= cfg.per_note_cap || uj >= cfg.per_note_cap {
            continue;
        }
        if let Some(u) = used.get_mut(i) {
            *u += 1;
        }
        if let Some(u) = used.get_mut(j) {
            *u += 1;
        }
        if let (Some(a), Some(b)) = (nodes.get(i), nodes.get(j)) {
            edges.push(SimilarPair {
                a: *a.min(b),
                b: *a.max(b),
                cosine,
                csls,
            });
        }
    }
    (r, edges)
}

/// The `k` best of `scored` (in row order), best first, ties to the lower row: the rule
/// [`Int8Matrix::top_k`] follows.
fn top_of(scored: impl Iterator<Item = (u32, f32)>, k: usize) -> Vec<(u32, f32)> {
    let mut best: Vec<(u32, f32)> = Vec::with_capacity(k + 1);
    if k == 0 {
        return best;
    }
    let mut floor = f32::NEG_INFINITY;
    for (j, c) in scored {
        if best.len() < k || c > floor {
            let at = best.partition_point(|(_, s)| *s >= c);
            best.insert(at, (j, c));
            best.truncate(k);
            if best.len() == k {
                floor = best.last().map_or(f32::NEG_INFINITY, |(_, s)| *s);
            }
        }
    }
    best
}

/// What an in-place update of a [`SimilarityIndex`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimilarUpdate {
    /// Notes whose vector was replaced.
    pub notes: usize,
    /// Neighbour lists that had to be scanned again in full (the edited note's own, and those
    /// of notes that had it as a neighbour).
    pub rescanned: usize,
    /// Similar edges that appeared.
    pub added: usize,
    /// Similar edges that went away.
    pub removed: usize,
}

/// The result of the similarity step: the edges, and what is needed to rank, explain and
/// re-query them.
#[derive(Debug, Clone)]
pub struct SimilarityIndex {
    nodes: Vec<NodeId>,
    keys: Vec<NoteKey>,
    node_row: HashMap<NodeId, usize>,
    raw: Int8Matrix,
    centred: Int8Matrix,
    blocks: Int8Matrix,
    block_meta: Vec<(u32, Range<usize>)>,
    block_span: Vec<Range<u32>>,
    /// Row to owning note row (`u32::MAX` for rows a replacement orphaned):
    /// the live query's row-to-owner map, O(1) per row instead of a span scan.
    block_owner: Vec<u32>,
    /// Note key to note row, for the live query's excluded note.
    key_row: HashMap<NoteKey, usize>,
    centring: Centring,
    knn: Vec<Vec<(u32, f32)>>,
    r: Vec<f32>,
    edges: Vec<SimilarPair>,
    cfg: SimilarConfig,
    dim: usize,
    fitted_over: usize,
    edits: usize,
    /// The last live query's answer and scratch, behind a mutex because
    /// [`query_passages`](Self::query_passages) takes `&self`.
    live_cache: LiveCacheCell,
}

/// One answered live query: the single retained entry (bounded by the
/// `MAX_CACHED_*` caps in `query_passages`).
#[derive(Debug, Clone)]
struct CachedQuery {
    text: String,
    excluded: Option<usize>,
    k: usize,
    generation: (usize, usize),
    embedder: usize,
    hits: Vec<SimilarPassage>,
}

/// The live query cache plus its reusable scratch buffers (embed output,
/// quantised query row, candidates), taken out while a fresh query runs.
#[derive(Debug, Clone, Default)]
struct LiveCache {
    last: Option<CachedQuery>,
    embed_buf: Vec<f32>,
    q_row: Vec<i8>,
    candidates: Vec<(u32, f32)>,
}

/// A locked cache with a clone (a cloned index gets its own deep copy of
/// the cache; `Mutex` itself does not implement `Clone`).
#[derive(Debug)]
struct LiveCacheCell(Mutex<LiveCache>);

impl Clone for LiveCacheCell {
    fn clone(&self) -> Self {
        Self(Mutex::new(
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        ))
    }
}

impl SimilarityIndex {
    /// Builds everything in one go.
    #[must_use]
    pub fn build(notes: Vec<(NodeId, EmbeddedNote)>, dim: usize, cfg: SimilarConfig) -> Self {
        SimilarityBuilder::new(notes, dim, cfg).run()
    }

    /// The edges that passed every rule.
    #[must_use]
    pub fn pairs(&self) -> &[SimilarPair] {
        &self.edges
    }

    /// Replaces the vectors of notes that changed, and brings the neighbour lists and the edges
    /// up to date without scanning every pair.
    ///
    /// The centring stays as it was fitted (see [`needs_refit`](Self::needs_refit)). For each
    /// changed note the scan is one row against all rows; only the lists that held the note are
    /// scanned again, and the note is inserted into the others by score. The result equals what
    /// [`SimilarityBuilder::with_centring`] gives for the same vectors and centring. Notes this
    /// index does not know are ignored; adding or removing notes needs a full build.
    ///
    /// `skip` is the same predicate [`SimilarityBuilder::finish_skipping`] takes. Pass no changes
    /// to select the edges again after a decision changed.
    ///
    /// ```
    /// use delu_embed::{Embedder, HashingEmbedder};
    /// use delu_graph::{ExtractConfig, GraphData, NoteKey, NoteSource, SimilarConfig, SimilarityIndex,
    ///     StemResolver, embed_notes, ingest};
    ///
    /// let emb = HashingEmbedder::new(64);
    /// let mut notes = Vec::new();
    /// for i in 0..4 {
    ///     notes.push(NoteSource::new(NoteKey::new(format!("n{i}.md"))?, format!("# N{i}\n\nRent caps and housing supply in city {i}.\n")));
    /// }
    /// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    /// let mut g = GraphData::default();
    /// let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    /// let vectors = embed_notes(&emb, &parsed, None);
    /// let rows: Vec<_> = parsed.iter().map(|p| p.node).zip(vectors.clone()).collect();
    /// let mut index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());
    /// let stats = index.update(vec![(parsed[0].node, vectors[1].clone())], &|_, _| false);
    /// assert_eq!(stats.notes, 1);
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    pub fn update(
        &mut self,
        changes: Vec<(NodeId, EmbeddedNote)>,
        skip: &dyn Fn(NodeId, NodeId) -> bool,
    ) -> SimilarUpdate {
        let before: std::collections::HashSet<(NodeId, NodeId)> =
            self.edges.iter().map(|e| (e.a, e.b)).collect();
        let mut stats = SimilarUpdate::default();
        for (node, note) in changes {
            if let Some(i) = self.row(node) {
                stats.rescanned += self.replace_row(i, note);
                stats.notes += 1;
                self.edits += 1;
            }
        }
        let (r, edges) = select(&self.nodes, &self.knn, &self.raw, &self.cfg, skip);
        self.r = r;
        self.edges = edges;
        let after: std::collections::HashSet<(NodeId, NodeId)> =
            self.edges.iter().map(|e| (e.a, e.b)).collect();
        stats.added = after.difference(&before).count();
        stats.removed = before.difference(&after).count();
        stats
    }

    /// Replaces row `i` and patches the lists. Returns how many lists were scanned in full.
    fn replace_row(&mut self, i: usize, note: EmbeddedNote) -> usize {
        let k = self.cfg.k;
        let ignored = self.keys.get(i).is_some_and(|key| {
            self.cfg
                .ignore_folders
                .iter()
                .any(|f| key.path().is_within(f))
        });
        let usable = note.vector.len() == self.dim && !ignored;
        self.raw.set(i, if usable { &note.vector } else { &[] });
        let centred = if usable {
            self.centring.apply(&note.vector)
        } else {
            None
        };
        self.centred.set(i, centred.as_deref().unwrap_or(&[]));
        // The old blocks stay behind as unused rows until the next full build:
        // orphan their owner entries, and give the appended rows to this note.
        if let Some(old) = self.block_span.get(i).cloned() {
            for row in old {
                if let Some(owner) = self.block_owner.get_mut(row as usize) {
                    *owner = u32::MAX;
                }
            }
        }
        let start = u32::try_from(self.block_meta.len()).unwrap_or(u32::MAX);
        let owner = u32::try_from(i).unwrap_or(u32::MAX);
        for b in note.blocks {
            self.blocks.push_raw(&b.row, b.scale);
            self.block_meta.push((b.block, b.bytes));
            self.block_owner.push(owner);
        }
        let end = u32::try_from(self.block_meta.len()).unwrap_or(u32::MAX);
        if let Some(span) = self.block_span.get_mut(i) {
            *span = start..end;
        }
        // Take the note out of every list that held it.
        let mut held_it = Vec::new();
        for (j, list) in self.knn.iter_mut().enumerate() {
            if j != i
                && let Some(p) = list.iter().position(|(x, _)| *x as usize == i)
            {
                list.remove(p);
                held_it.push(j);
            }
        }
        let mut rescanned = 0;
        if self.centred.has(i) {
            let dots = self.centred.dots(i);
            let own = top_of(
                dots.iter()
                    .enumerate()
                    .filter(|(j, _)| self.centred.has(*j))
                    .map(|(j, d)| {
                        (
                            u32::try_from(j).unwrap_or(u32::MAX),
                            self.centred.score_of(i, j, *d),
                        )
                    }),
                k,
            );
            if let Some(slot) = self.knn.get_mut(i) {
                *slot = own;
            }
            rescanned += 1;
            let held: std::collections::HashSet<usize> = held_it.iter().copied().collect();
            for (j, d) in dots.iter().enumerate() {
                if j == i || !self.centred.has(j) || held.contains(&j) {
                    continue;
                }
                let c = self.centred.score_of(j, i, *d);
                if let Some(list) = self.knn.get_mut(j) {
                    let at = list.partition_point(|(x, s)| {
                        let order = s.total_cmp(&c);
                        order.is_gt() || (order.is_eq() && (*x as usize) < i)
                    });
                    if at < k {
                        list.insert(at, (u32::try_from(i).unwrap_or(u32::MAX), c));
                        list.truncate(k);
                    }
                }
            }
        } else if let Some(slot) = self.knn.get_mut(i) {
            slot.clear();
        }
        for j in held_it {
            let list = self.centred.top_k(j, k);
            if let Some(slot) = self.knn.get_mut(j) {
                *slot = list;
            }
            rescanned += 1;
        }
        rescanned
    }

    /// How many notes have been replaced since the centring was fitted.
    #[must_use]
    pub fn edits_since_fit(&self) -> usize {
        self.edits
    }

    /// True once enough notes have changed since the centring was fitted (one in twenty, and at
    /// least 32) that it may no longer suit the vault; build the index again then.
    #[must_use]
    pub fn needs_refit(&self) -> bool {
        self.edits >= (self.fitted_over / 20).max(32)
    }

    /// The centring that was fitted.
    #[must_use]
    pub fn centring(&self) -> &Centring {
        &self.centring
    }

    /// Notes that took part (had a vector and were not in an ignored folder).
    #[must_use]
    pub fn indexed_notes(&self) -> usize {
        (0..self.nodes.len())
            .filter(|i| self.centred.has(*i))
            .count()
    }

    fn row(&self, n: NodeId) -> Option<usize> {
        self.node_row.get(&n).copied()
    }

    /// The score of a pair under a ranking mode. `None` if either note has no vector.
    #[must_use]
    pub fn score(&self, a: NodeId, b: NodeId, mode: RankMode) -> Option<f32> {
        let (i, j) = (self.row(a)?, self.row(b)?);
        if !self.centred.has(i) || !self.centred.has(j) {
            return None;
        }
        Some(match mode {
            RankMode::Raw => self.raw.cos(i, j),
            RankMode::Centred => self.centred.cos(i, j),
            RankMode::Csls => {
                2.0 * self.centred.cos(i, j)
                    - self.r.get(i).copied().unwrap_or(0.0)
                    - self.r.get(j).copied().unwrap_or(0.0)
            }
        })
    }

    /// Every other note ranked against `node`, best first, at most `limit`. This scans all
    /// notes; use it for evals and one-off lookups, not per frame.
    #[must_use]
    pub fn rank(&self, node: NodeId, mode: RankMode, limit: usize) -> Vec<(NodeId, f32)> {
        let Some(i) = self.row(node) else {
            return Vec::new();
        };
        let mut out: Vec<(NodeId, f32)> = (0..self.nodes.len())
            .filter(|j| *j != i)
            .filter_map(|j| {
                let other = *self.nodes.get(j)?;
                Some((other, self.score(node, other, mode)?))
            })
            .collect();
        out.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
        out.truncate(limit);
        out
    }

    /// The nearest neighbours found for `node` (centred cosine), best first.
    #[must_use]
    pub fn neighbours(&self, node: NodeId) -> Vec<(NodeId, f32)> {
        self.row(node)
            .and_then(|i| self.knn.get(i))
            .map_or_else(Vec::new, |l| {
                l.iter()
                    .filter_map(|(j, c)| Some((*self.nodes.get(*j as usize)?, *c)))
                    .collect()
            })
    }

    /// The best matching blocks of two notes: the "why" behind a similar edge.
    ///
    /// The block product is capped: past 4096 comparisons the spans are
    /// sampled evenly (at most 64 blocks a side) instead of compared whole, so two
    /// 2,000-paragraph notes cost the same bounded work as two small ones. The best
    /// pair still comes back; past the cap it is the best of the sample, not of every
    /// pair.
    #[must_use]
    pub fn passage_pair(&self, a: NodeId, b: NodeId) -> Option<PassagePair> {
        let (ra, rb) = (self.row(a)?, self.row(b)?);
        let (sa, sb) = (self.block_span.get(ra)?, self.block_span.get(rb)?);
        let (xs, ys) = Self::capped_spans(sa, sb);
        let mut best: Option<(u32, u32, f32)> = None;
        for &x in &xs {
            for &y in &ys {
                let c = self.blocks.cos(x as usize, y as usize);
                if best.is_none_or(|(_, _, s)| c > s) {
                    best = Some((x, y, c));
                }
            }
        }
        let (x, y, score) = best?;
        let (ba, bytes_a) = self.block_meta.get(x as usize)?;
        let (bb, bytes_b) = self.block_meta.get(y as usize)?;
        Some(PassagePair {
            a_block: *ba,
            a_bytes: bytes_a.clone(),
            b_block: *bb,
            b_bytes: bytes_b.clone(),
            score,
        })
    }

    /// Most block-to-block comparisons `passage_pair` makes for one pair of notes.
    const MAX_PASSAGE_DOTS: usize = 4096;

    /// The block spans to compare: whole spans within the cap, else evenly sampled to
    /// at most 64 blocks a side (the cap's square root), so the product stays bounded.
    fn capped_spans(sa: &std::ops::Range<u32>, sb: &std::ops::Range<u32>) -> (Vec<u32>, Vec<u32>) {
        let (na, nb) = (sa.len(), sb.len());
        if na.saturating_mul(nb) <= Self::MAX_PASSAGE_DOTS {
            return (sa.clone().collect(), sb.clone().collect());
        }
        let pick = |s: &std::ops::Range<u32>| -> Vec<u32> {
            let n = s.len();
            let take = n.min(64);
            (0..take)
                .map(|i| s.start + u32::try_from(i * n / take.max(1)).unwrap_or(u32::MAX))
                .collect()
        };
        (pick(sa), pick(sb))
    }

    /// Live passage query ("similar while you write"): embeds `text` once and ranks the
    /// retained block rows against it, best first, at most `k`. Scores below
    /// [`cfg.min_cosine`](SimilarConfig::min_cosine) drop, the `exclude` note's own rows
    /// never match, and each (note, block) appears once at its best score. Only pointers
    /// come back: no text crosses this API. An unavailable embedder, one whose vectors are
    /// not this index's `dim` long, or text with nothing to embed gives no hits, never a
    /// panic.
    ///
    /// Rows map to their owning note through the owner table built with the
    /// index (rows a replacement left behind are ownerless and never match),
    /// and the excluded note is one hash lookup. The last answer is retained
    /// (one entry, bounded — see the caps in the body) keyed by the exact
    /// text, the excluded note, `k`, the index generation (its edit count
    /// and block count, so an [`update`](Self::update) or a rebuild can never
    /// serve a stale answer) and the embedder object's address: a repeat of
    /// the last query through the same embedder object skips embedding and
    /// scanning entirely, and any other embedder object recomputes.
    /// Candidates are fetched wider than `k` and widened again, bounded,
    /// only when duplicate rows ate slots.
    ///
    /// ```
    /// use delu_embed::{Embedder, HashingEmbedder};
    /// use delu_graph::{ExtractConfig, GraphData, NoteKey, NoteSource, SimilarConfig,
    ///     SimilarityIndex, StemResolver, embed_notes, ingest};
    ///
    /// let emb = HashingEmbedder::new(256);
    /// let passage = "Rent caps reduce housing supply in cities where tenants struggle.";
    /// let notes = vec![
    ///     NoteSource::new(NoteKey::new("a.md")?, format!("# A\n\n{passage}\n")),
    ///     NoteSource::new(NoteKey::new("b.md")?, format!("# B\n\n{passage}\n")),
    ///     NoteSource::new(NoteKey::new("c.md")?, "# C\n\nTomato seedlings need sunlight water and patience.\n".to_owned()),
    /// ];
    /// let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
    /// let mut g = GraphData::default();
    /// let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
    /// let embedded = embed_notes(&emb, &parsed, None);
    /// let rows: Vec<_> = parsed.iter().map(|p| p.node).zip(embedded).collect();
    /// let index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());
    /// let hits = index.query_passages(&emb, &NoteKey::new("a.md")?, passage, 5);
    /// assert_eq!(hits.len(), 1);
    /// assert_eq!(hits[0].key.as_str(), "b.md");
    /// assert!(hits[0].score > 0.9);
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    #[must_use]
    pub fn query_passages(
        &self,
        embedder: &dyn Embedder,
        exclude: &NoteKey,
        text: &str,
        k: usize,
    ) -> Vec<SimilarPassage> {
        // The cache retains one entry, bounded: a query text up to 8 KiB and
        // `k` up to 64 (the live panel asks for five). Larger asks recompute.
        const MAX_CACHED_TEXT: usize = 8_192;
        const MAX_CACHED_K: usize = 64;
        if k == 0 || self.dim == 0 || !embedder.available() || embedder.dim() != self.dim {
            return Vec::new();
        }
        let excluded = self.key_row.get(exclude).copied();
        let generation = (self.edits, self.blocks.len());
        let embedder_id = std::ptr::from_ref::<dyn Embedder>(embedder).addr();
        {
            let cache = self.live_cache();
            if let Some(c) = &cache.last
                && c.text == text
                && c.excluded == excluded
                && c.k == k
                && c.generation == generation
                && c.embedder == embedder_id
            {
                return c.hits.clone();
            }
        }
        let (mut embed_buf, mut q_row, mut candidates) = {
            let mut cache = self.live_cache();
            (
                std::mem::take(&mut cache.embed_buf),
                std::mem::take(&mut cache.q_row),
                std::mem::take(&mut cache.candidates),
            )
        };
        let (hits, cacheable) = self.query_passages_fresh(
            embedder,
            excluded,
            text,
            k,
            &mut embed_buf,
            &mut q_row,
            &mut candidates,
        );
        {
            let mut cache = self.live_cache();
            if cacheable && text.len() <= MAX_CACHED_TEXT && k <= MAX_CACHED_K {
                cache.last = Some(CachedQuery {
                    text: text.to_owned(),
                    excluded,
                    k,
                    generation,
                    embedder: embedder_id,
                    hits: hits.clone(),
                });
            }
            cache.embed_buf = embed_buf;
            cache.q_row = q_row;
            cache.candidates = candidates;
        }
        hits
    }

    /// The live cache lock; a poisoned lock keeps its (still consistent) state.
    fn live_cache(&self) -> std::sync::MutexGuard<'_, LiveCache> {
        self.live_cache
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The uncached half of [`query_passages`](Self::query_passages): embed
    /// into the reused `embed_buf`, quantise into `q_row`, scan into
    /// `candidates`. The bool is false only when embedding itself failed
    /// (wrong length, no direction), the answer must not be cached.
    #[allow(
        clippy::too_many_arguments,
        reason = "the scratch buffers travel together"
    )]
    fn query_passages_fresh(
        &self,
        embedder: &dyn Embedder,
        excluded: Option<usize>,
        text: &str,
        k: usize,
        embed_buf: &mut Vec<f32>,
        q_row: &mut Vec<i8>,
        candidates: &mut Vec<(u32, f32)>,
    ) -> (Vec<SimilarPassage>, bool) {
        // Candidate rows fetched per scan: wider than `k` so duplicate rows
        // cannot starve the result, bounded so a scan stays cheap.
        const MAX_CANDIDATES: usize = 1024;
        embedder.embed_into(text, embed_buf);
        if embed_buf.len() != self.dim || !unit(embed_buf) {
            return (Vec::new(), false);
        }
        let q_scale = quantise_into(embed_buf, q_row);
        if q_scale <= 0.0 || !q_scale.is_finite() {
            return (Vec::new(), false);
        }
        let total = self.blocks.len();
        if total == 0 {
            return (Vec::new(), true);
        }
        let mut want = k.saturating_mul(4).min(total);
        loop {
            // Orphaned rows and the excluded note's rows never enter the
            // scan, and scores below the passage floor are pruned inside it, so
            // every candidate is a potential hit.
            self.blocks.top_k_query_owned_into(
                q_row,
                q_scale,
                want,
                &self.block_owner,
                excluded,
                self.cfg.passage_min_cosine,
                candidates,
            );
            let mut out: Vec<SimilarPassage> = Vec::with_capacity(k.min(candidates.len()));
            let mut lost = false;
            for &(row, score) in candidates.iter() {
                let Some(owner) = self.block_owner.get(row as usize).copied() else {
                    lost = true;
                    continue;
                };
                let Some((key, (block, bytes))) = self
                    .keys
                    .get(owner as usize)
                    .zip(self.block_meta.get(row as usize))
                else {
                    lost = true;
                    continue;
                };
                if out.iter().any(|p| &p.key == key && p.block == *block) {
                    lost = true;
                    continue;
                }
                out.push(SimilarPassage {
                    key: key.clone(),
                    block: *block,
                    bytes: bytes.clone(),
                    score,
                });
                if out.len() >= k {
                    break;
                }
            }
            // `candidates.len() < want` means the scan already looked at
            // every row: widening cannot add a hit above the floor.
            if out.len() >= k
                || !lost
                || candidates.len() < want
                || want >= total
                || want >= MAX_CANDIDATES
            {
                out.truncate(k);
                return (out, true);
            }
            want = want.saturating_mul(2).min(total);
        }
    }

    /// The key of the note on row `node`.
    #[must_use]
    pub fn key_of(&self, node: NodeId) -> Option<&NoteKey> {
        self.row(node).and_then(|i| self.keys.get(i))
    }

    /// Hubness of the neighbour lists and of the kept edges.
    #[must_use]
    pub fn hubness(&self) -> HubStats {
        let n = self.nodes.len();
        let mut occurrence = vec![0.0_f64; n];
        for l in &self.knn {
            for (j, _) in l {
                if let Some(o) = occurrence.get_mut(*j as usize) {
                    *o += 1.0;
                }
            }
        }
        let skewness = skewness(&occurrence);
        let mut degree = vec![0_usize; n];
        for e in &self.edges {
            for node in [e.a, e.b] {
                if let Some(d) = self.row(node).and_then(|i| degree.get_mut(i)) {
                    *d += 1;
                }
            }
        }
        let total: usize = degree.iter().sum();
        let mut sorted = degree.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let top = (n / 100).max(1);
        let top_sum: usize = sorted.iter().take(top).sum();
        HubStats {
            skewness,
            top_percent_edge_share: if total == 0 {
                0.0
            } else {
                top_sum as f64 / total as f64
            },
            max_degree: sorted.first().copied().unwrap_or(0),
        }
    }

    /// Writes the similar edges into the graph, without evidence (it is found on demand).
    pub fn add_edges(
        &self,
        data: &mut GraphData,
        now: i64,
        basis_of: &dyn Fn(NodeId, NodeId) -> String,
    ) {
        for p in &self.edges {
            let (Some(ka), Some(kb)) = (
                data.node(p.a).and_then(|n| n.note()).map(|n| n.key.clone()),
                data.node(p.b).and_then(|n| n.note()).map(|n| n.key.clone()),
            ) else {
                continue;
            };
            let id = EdgeId::derive(EdgeType::SimilarTo, ka.as_str(), kb.as_str(), "");
            let mut e = Edge::new(EdgeType::SimilarTo, p.a, p.b, Origin::Computed, id);
            e.weight = Weight::new(p.cosine);
            e.at = now;
            e.basis = basis_of(p.a, p.b);
            e.similarity = Some(Similarity {
                cosine: p.cosine,
                csls: p.csls,
                mutual: true,
            });
            data.add_edge(e);
        }
    }
}

/// How unevenly notes appear in each other's neighbour lists.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HubStats {
    /// Skewness of how often each note appears in neighbour lists (k-occurrence). Near 0 is even;
    /// large and positive means a few hubs.
    pub skewness: f64,
    /// Share of similar edges that touch the busiest 1 % of notes.
    pub top_percent_edge_share: f64,
    /// Most similar edges on one note.
    pub max_degree: usize,
}

fn skewness(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    if n < 3.0 {
        return 0.0;
    }
    let mean = xs.iter().sum::<f64>() / n;
    let m2 = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let m3 = xs.iter().map(|x| (x - mean).powi(3)).sum::<f64>() / n;
    if m2 <= f64::EPSILON {
        0.0
    } else {
        m3 / m2.powf(1.5)
    }
}

/// The quote for a passage: the start of the block, at most `max_chars` characters, cut at a
/// word boundary, as an anchor in `text`. The text is verbatim, so it always grounds.
#[must_use]
pub fn passage_evidence(
    key: &NoteKey,
    text: &str,
    bytes: &Range<usize>,
    block: u32,
    max_chars: usize,
) -> Option<Evidence> {
    let block_text = text.get(bytes.clone())?;
    let start_char = text.get(..bytes.start)?.chars().count();
    let total = block_text.chars().count();
    let mut len = total;
    if len > max_chars {
        let cut: String = block_text.chars().take(max_chars).collect();
        let at = cut.rfind(char::is_whitespace).unwrap_or(cut.len());
        len = cut
            .get(..at)
            .map_or(max_chars, |s| s.chars().count())
            .max(1);
    }
    let anchor = Anchor::from_range(text, start_char, start_char + len);
    (!anchor.exact.trim().is_empty()).then(|| Evidence {
        note: key.clone(),
        block,
        anchor,
        cut: len < total,
    })
}

#[cfg(test)]
mod cached_vector_tests {
    use super::*;
    use crate::vectors::quantise16;
    use crate::{ExtractConfig, GraphData, NoteKey, NoteSource, StemResolver, ingest};
    use delu_embed::HashingEmbedder;

    /// A note's vector is already what the cache gives back, so building from a first read and from the cache
    /// make the same similarities (a pair near the threshold is not in one and out of the other).
    #[test]
    fn a_vector_is_made_as_the_cache_keeps_it() {
        let notes: Vec<NoteSource> = (0..6)
            .map(|i| {
                NoteSource::new(
                    NoteKey::new(format!("n{i}.md")).unwrap(),
                    format!("# N{i}\n\nStreet {i} is a room without a ceiling, and rooms need walls and doors.\n"),
                )
            })
            .collect();
        let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
        let mut g = GraphData::default();
        let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
        for n in embed_notes(&HashingEmbedder::new(64), &parsed, None) {
            assert_eq!(n.vector.len(), 64);
            assert_eq!(
                n.vector,
                as_cached(&n.vector),
                "the cache would give back the same numbers"
            );
            let (row, scale) = quantise16(&n.vector);
            let back: Vec<f32> = row.iter().map(|x| f32::from(*x) * scale).collect();
            assert_eq!(
                back, n.vector,
                "and exactly: the same scale and the same numbers"
            );
        }
    }

    #[test]
    fn passage_spans_are_capped_before_the_product_grows() {
        let (xs, ys) = SimilarityIndex::capped_spans(&(0..2_000), &(0..2_000));
        assert!(xs.len() <= 64 && ys.len() <= 64, "bounded sampling");
        assert_eq!(xs.first(), Some(&0));
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "strictly increasing");
        let (small_a, small_b) = SimilarityIndex::capped_spans(&(5..15), &(0..3));
        assert_eq!(small_a, (5..15).collect::<Vec<_>>());
        assert_eq!(small_b, vec![0, 1, 2]);
    }
}

#[cfg(test)]
mod query_passage_tests {
    use super::*;
    use crate::{ExtractConfig, GraphData, NoteKey, NoteSource, ParsedNote, StemResolver, ingest};
    use delu_embed::{Embedder, HashingEmbedder};

    const A_TEXT: &str =
        "# A\n\nRent caps reduce housing supply in cities where tenants struggle.\n";
    const A_PASSAGE: &str = "Rent caps reduce housing supply in cities where tenants struggle.";
    const B_TEXT: &str =
        "# B\n\nRent caps reduce housing supply in cities where tenants struggle.\n";
    const C_TEXT: &str =
        "# C\n\nRent caps reduce housing supply in suburbs with gardens and lawns.\n";
    const D_TEXT: &str =
        "# D\n\nTomato seedlings need sunlight water and patience through spring.\n";

    fn fixture() -> (
        Vec<ParsedNote>,
        Vec<EmbeddedNote>,
        SimilarityIndex,
        HashingEmbedder,
    ) {
        let entries = [
            ("a.md", A_TEXT),
            ("b.md", B_TEXT),
            ("c.md", C_TEXT),
            ("d.md", D_TEXT),
        ];
        let notes: Vec<NoteSource> = entries
            .iter()
            .map(|(k, t)| NoteSource::new(NoteKey::new(*k).unwrap(), (*t).to_owned()))
            .collect();
        let resolver = StemResolver::new(notes.iter().map(|n| &n.key));
        let mut g = GraphData::default();
        let parsed = ingest(&notes, &resolver, &ExtractConfig::default(), 0, &mut g);
        let emb = HashingEmbedder::new(256);
        let embedded = embed_notes(&emb, &parsed, None);
        let rows: Vec<_> = parsed
            .iter()
            .map(|p| p.node)
            .zip(embedded.clone())
            .collect();
        let index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());
        (parsed, embedded, index, emb)
    }

    fn key(s: &str) -> NoteKey {
        NoteKey::new(s).unwrap()
    }

    #[test]
    fn query_passages_ranks_excludes_and_floors() {
        let (_, _, index, emb) = fixture();
        let cfg_floor = index.cfg.passage_min_cosine;
        let hits = index.query_passages(&emb, &key("a.md"), A_PASSAGE, 5);
        assert_eq!(
            hits.first().map(|h| h.key.as_str()),
            Some("b.md"),
            "the identical passage ranks first: {hits:?}"
        );
        assert!(
            hits[0].score > 0.9,
            "identical text scores near 1: {}",
            hits[0].score
        );
        assert!(
            hits.iter().all(|h| h.score >= cfg_floor),
            "nothing below passage_min_cosine survives"
        );
        assert!(
            hits.iter().all(|h| h.key.as_str() != "a.md"),
            "the excluded note never appears: {hits:?}"
        );
        assert!(
            hits.iter().all(|h| h.key.as_str() != "d.md"),
            "an unrelated passage is floored out: {hits:?}"
        );
        assert_eq!(
            hits.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(),
            ["b.md", "c.md"]
        );
        let seen: std::collections::HashSet<(&NoteKey, u32)> =
            hits.iter().map(|h| (&h.key, h.block)).collect();
        assert_eq!(seen.len(), hits.len(), "no (note, block) is doubled");
        let hit = &hits[0];
        assert_eq!(
            &B_TEXT[hit.bytes.clone()],
            A_PASSAGE,
            "bytes point at the passage in the hit note"
        );
        let ev = passage_evidence(&hit.key, B_TEXT, &hit.bytes, hit.block, 240)
            .expect("the hit grounds");
        assert_eq!(ev.note, hit.key);
        assert_eq!(ev.block, hit.block);
        assert_eq!(ev.anchor.exact, A_PASSAGE, "the quote is word-for-word");
    }

    #[test]
    fn passage_evidence_flags_a_quote_cut_at_the_cap() {
        // A block longer than the cap: the quote is its verbatim start, flagged cut
        // so the panel can mark the excerpt instead of presenting it as whole.
        let long = "word ".repeat(120);
        let text = format!("# T\n\n{long}\n");
        let start = text.find("word").expect("the block starts");
        let ev = passage_evidence(&key("t.md"), &text, &(start..start + long.len()), 1, 240)
            .expect("grounds");
        assert!(ev.cut, "a capped quote is flagged cut");
        assert!(
            long.starts_with(&ev.anchor.exact),
            "the quote stays verbatim"
        );
        assert!(ev.anchor.exact.chars().count() <= 240);
        // A block within the cap is whole.
        let short = "# T\n\nShort block.\n";
        let s = short.find("Short").expect("the block starts");
        let ev = passage_evidence(&key("t.md"), short, &(s..s + 12), 1, 240).expect("grounds");
        assert!(!ev.cut, "a whole block is not cut");
        assert_eq!(ev.anchor.exact, "Short block.");
    }

    #[test]
    fn query_passages_rejects_wrong_dim_unavailable_and_empty() {
        struct WrongDim;
        impl Embedder for WrongDim {
            fn dim(&self) -> usize {
                32
            }
            fn embed(&self, _text: &str) -> Vec<f32> {
                vec![1.0; 32]
            }
        }
        struct Unavailable(HashingEmbedder);
        impl Embedder for Unavailable {
            fn dim(&self) -> usize {
                self.0.dim()
            }
            fn embed(&self, text: &str) -> Vec<f32> {
                self.0.embed(text)
            }
            fn available(&self) -> bool {
                false
            }
        }
        let (_, _, index, emb) = fixture();
        assert!(
            index
                .query_passages(&WrongDim, &key("a.md"), A_PASSAGE, 5)
                .is_empty(),
            "a wrong-dimension embedder gives no hits"
        );
        assert!(
            index
                .query_passages(&Unavailable(emb), &key("a.md"), A_PASSAGE, 5)
                .is_empty(),
            "an unavailable embedder gives no hits"
        );
        let emb = HashingEmbedder::new(256);
        assert!(
            index.query_passages(&emb, &key("a.md"), "", 5).is_empty(),
            "empty text gives no hits"
        );
        assert!(
            index
                .query_passages(&emb, &key("a.md"), A_PASSAGE, 0)
                .is_empty(),
            "k == 0 gives no hits"
        );
    }

    #[test]
    fn query_passages_dedupes_a_replaced_note() {
        let (parsed, embedded, mut index, emb) = fixture();
        // Replacing b appends new block rows; the old rows stay behind unowned.
        let stats = index.update(vec![(parsed[1].node, embedded[1].clone())], &|_, _| false);
        assert_eq!(stats.notes, 1);
        let hits = index.query_passages(&emb, &key("a.md"), A_PASSAGE, 5);
        let b_hits: Vec<_> = hits.iter().filter(|h| h.key.as_str() == "b.md").collect();
        assert_eq!(b_hits.len(), 1, "one hit per (note, block): {hits:?}");
        assert_eq!(hits.first().map(|h| h.key.as_str()), Some("b.md"));
    }

    #[test]
    fn query_passages_repeats_from_cache_and_recomputes_after_an_update() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(HashingEmbedder, AtomicUsize);
        impl Embedder for Counting {
            fn dim(&self) -> usize {
                self.0.dim()
            }
            fn embed(&self, text: &str) -> Vec<f32> {
                self.1.fetch_add(1, Ordering::Relaxed);
                self.0.embed(text)
            }
        }
        let (parsed, embedded, mut index, _) = fixture();
        let counting = Counting(HashingEmbedder::new(256), AtomicUsize::new(0));
        let count = || counting.1.load(Ordering::Relaxed);
        let first = index.query_passages(&counting, &key("a.md"), A_PASSAGE, 5);
        assert_eq!(count(), 1, "the first query embeds once");
        let repeated = index.query_passages(&counting, &key("a.md"), A_PASSAGE, 5);
        assert_eq!(repeated, first, "a repeat returns the same hits");
        assert_eq!(count(), 1, "a repeat does not embed again");
        let reexcluded = index.query_passages(&counting, &key("b.md"), A_PASSAGE, 5);
        assert_eq!(count(), 2, "a different excluded note recomputes");
        assert_ne!(reexcluded, first);
        let recached = index.query_passages(&counting, &key("a.md"), A_PASSAGE, 5);
        assert_eq!(recached, first);
        assert_eq!(count(), 3, "switching the excluded note back recomputes");
        // Replacing b with the tomato note's blocks must not serve the
        // cached answer: the generation moved, so the query recomputes and
        // b (now tomato under b's key) falls below the floor.
        let stats = index.update(vec![(parsed[1].node, embedded[3].clone())], &|_, _| false);
        assert_eq!(stats.notes, 1);
        let after = index.query_passages(&counting, &key("a.md"), A_PASSAGE, 5);
        assert_eq!(count(), 4, "an update invalidates the cached answer");
        assert!(
            after.iter().all(|h| h.key.as_str() != "b.md"),
            "b's old passage is gone: {after:?}"
        );
        assert_eq!(
            index.query_passages(&counting, &key("a.md"), A_PASSAGE, 5),
            after,
            "and the new answer caches again"
        );
        assert_eq!(count(), 4);
    }

    /// Budget check for CONSTITUTION article 4 and the connections-redesign
    /// budget table: a query over 5,000 notes is at most 2 ms at p95 (the
    /// slice-C launch measured 0.31 ms against a 10 ms gate; the perf pass
    /// tightened it). A query adds no block rows; it retains only the
    /// one-entry cache (bounded in `query_passages`) and its scratch. Run with:
    /// `cargo test --release -p delu-graph query_passages_budget -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark: run by hand"]
    #[expect(
        clippy::disallowed_methods,
        reason = "a bench measures time; core code never does"
    )]
    fn query_passages_budget_5k_notes() {
        use crate::synthetic_vault;
        use std::time::{Duration, Instant};

        let vault = synthetic_vault(5_000, 7);
        let resolver = StemResolver::new(vault.notes.iter().map(|n| &n.key));
        let mut g = GraphData::default();
        let parsed = ingest(
            &vault.notes,
            &resolver,
            &ExtractConfig::default(),
            0,
            &mut g,
        );
        let emb = HashingEmbedder::new(384);
        let embedded = embed_notes(&emb, &parsed, None);
        let rows: Vec<_> = parsed
            .iter()
            .map(|p| p.node)
            .zip(embedded.clone())
            .collect();
        let index = SimilarityIndex::build(rows, emb.dim(), SimilarConfig::default());
        let blocks_before = index.blocks.len();
        let table_kib = (blocks_before * emb.dim() + blocks_before * 4) / 1024;
        let queries: Vec<String> = parsed[10..31]
            .iter()
            .filter_map(|p| p.passages.first().map(|b| b.text.clone()))
            .collect();
        assert!(!queries.is_empty(), "the vault produced passages to query");
        let exclude = parsed[0].key.clone();
        let mut times: Vec<Duration> = queries
            .iter()
            .map(|q| {
                let t = Instant::now();
                let hits = index.query_passages(&emb, &exclude, q, 5);
                let _ = hits.len();
                t.elapsed()
            })
            .collect();
        assert_eq!(
            index.blocks.len(),
            blocks_before,
            "a query adds no block rows"
        );
        times.sort_unstable();
        let median = times[times.len() / 2];
        let p95 = times[((times.len() * 95) / 100).min(times.len() - 1)];
        let cached_text = index
            .live_cache()
            .last
            .as_ref()
            .map_or(0, |last| last.text.len());
        eprintln!(
            "query_passages 5,000 notes: {} blocks, block table ~{table_kib} KiB int8 retained by the build, owner table {} KiB, key map {} entries, cached query {cached_text} bytes, median {median:?}, p95 {p95:?}",
            index.blocks.len(),
            index.block_owner.len() * 4 / 1024,
            index.key_row.len()
        );
        assert!(
            p95 <= Duration::from_millis(2),
            "p95 {p95:?} over the 2 ms native gate at 5,000 notes"
        );
    }
}
