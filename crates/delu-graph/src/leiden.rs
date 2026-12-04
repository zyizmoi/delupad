//! Leiden community detection (Traag, Waltman and van Eck, 2019), written for this crate.
//!
//! No maintained crate fit: `leiden-rs` (MIT or Apache) pulls `rand` and so `getrandom`, which
//! does not build for `wasm32-unknown-unknown` without a JavaScript backend and a build flag;
//! `single-clustering` and `fa-leiden-cd` have non-standard licences and need `rayon`; `graphrs`
//! needs `rayon` and `rand`. Here the seed is an input, there is no thread, and the code is about 350
//! lines. It is tested on Zachary's karate club and on planted partitions.
//!
//! Quality is modularity with a resolution γ. Each round moves nodes between communities with a
//! queue (fast local moving), refines every community into well-connected sub-communities, and
//! aggregates on the refined partition, which is what keeps communities connected.

use crate::rng::Rng;
use std::collections::VecDeque;

/// An undirected weighted graph in compressed rows. Self-loops are ignored: they do not change
/// which moves are good.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightedGraph {
    offsets: Vec<usize>,
    targets: Vec<u32>,
    weights: Vec<f64>,
    strength: Vec<f64>,
}

impl WeightedGraph {
    /// Builds a graph of `n` nodes from `(a, b, weight)` edges. Repeated pairs are summed,
    /// non-positive or non-finite weights, self-loops and out-of-range nodes are dropped.
    ///
    /// ```
    /// use delu_graph::WeightedGraph;
    /// let g = WeightedGraph::from_edges(3, &[(0, 1, 1.0), (1, 0, 1.0), (1, 2, 0.5), (2, 2, 9.0)]);
    /// assert_eq!(g.len(), 3);
    /// assert_eq!(g.total_weight(), 5.0, "twice the sum of the edge weights: 2 + 2 * 0.5 + ...");
    /// ```
    #[must_use]
    pub fn from_edges(n: usize, edges: &[(u32, u32, f64)]) -> Self {
        let mut rows: Vec<Vec<(u32, f64)>> = vec![Vec::new(); n];
        for &(a, b, w) in edges {
            let (ai, bi) = (a as usize, b as usize);
            if ai == bi || ai >= n || bi >= n || !(w.is_finite() && w > 0.0) {
                continue;
            }
            if let Some(r) = rows.get_mut(ai) {
                r.push((b, w));
            }
            if let Some(r) = rows.get_mut(bi) {
                r.push((a, w));
            }
        }
        let mut offsets = Vec::with_capacity(n + 1);
        let mut targets = Vec::new();
        let mut weights = Vec::new();
        let mut strength = Vec::with_capacity(n);
        offsets.push(0);
        for r in &mut rows {
            r.sort_by_key(|(t, _)| *t);
            let mut s = 0.0;
            let mut i = 0;
            while let Some(&(t, _)) = r.get(i) {
                let mut w = 0.0;
                while let Some(&(t2, w2)) = r.get(i) {
                    if t2 != t {
                        break;
                    }
                    w += w2;
                    i += 1;
                }
                targets.push(t);
                weights.push(w);
                s += w;
            }
            strength.push(s);
            offsets.push(targets.len());
        }
        Self {
            offsets,
            targets,
            weights,
            strength,
        }
    }

    /// Number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.strength.len()
    }

    /// True for a graph with no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strength.is_empty()
    }

    /// Sum of all node strengths (twice the total edge weight).
    #[must_use]
    pub fn total_weight(&self) -> f64 {
        self.strength.iter().sum()
    }

    fn neighbours(&self, v: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let range = self.offsets.get(v).copied().unwrap_or(0)
            ..self.offsets.get(v + 1).copied().unwrap_or(0);
        range.filter_map(move |i| Some((*self.targets.get(i)? as usize, *self.weights.get(i)?)))
    }

    fn strength(&self, v: usize) -> f64 {
        self.strength.get(v).copied().unwrap_or(0.0)
    }

    /// Modularity of `community` (one label per node) at resolution `gamma`.
    ///
    /// ```
    /// use delu_graph::WeightedGraph;
    /// // Two triangles joined by one edge.
    /// let e = [(0,1,1.0),(1,2,1.0),(0,2,1.0),(3,4,1.0),(4,5,1.0),(3,5,1.0),(2,3,1.0)];
    /// let g = WeightedGraph::from_edges(6, &e);
    /// let q = g.modularity(&[0, 0, 0, 1, 1, 1], 1.0);
    /// assert!((q - 0.357).abs() < 0.001);
    /// ```
    #[must_use]
    pub fn modularity(&self, community: &[u32], gamma: f64) -> f64 {
        let total = self.total_weight();
        if total <= 0.0 {
            return 0.0;
        }
        let k = community.iter().map(|c| *c as usize + 1).max().unwrap_or(0);
        let mut internal = vec![0.0; k];
        let mut strength = vec![0.0; k];
        for v in 0..self.len() {
            let Some(&cv) = community.get(v) else {
                continue;
            };
            if let Some(s) = strength.get_mut(cv as usize) {
                *s += self.strength(v);
            }
            for (u, w) in self.neighbours(v) {
                if community.get(u) == Some(&cv)
                    && let Some(i) = internal.get_mut(cv as usize)
                {
                    *i += w;
                }
            }
        }
        internal
            .iter()
            .zip(&strength)
            .map(|(l, s)| l / total - gamma * (s / total).powi(2))
            .sum()
    }

    /// Splits every community into its connected parts. Returns the new labels (numbered from 0
    /// in order of first appearance) and how many communities had to be split.
    #[must_use]
    pub fn split_disconnected(&self, community: &[u32]) -> (Vec<u32>, usize) {
        let n = self.len();
        let mut label = vec![u32::MAX; n];
        let mut next = 0_u32;
        let mut split = 0;
        let mut seen_parts: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        for s in 0..n {
            if label.get(s) != Some(&u32::MAX) {
                continue;
            }
            let c = community.get(s).copied().unwrap_or(0);
            let mut stack = vec![s];
            if let Some(l) = label.get_mut(s) {
                *l = next;
            }
            while let Some(v) = stack.pop() {
                for (u, _) in self.neighbours(v) {
                    if community.get(u) == Some(&c)
                        && label.get(u) == Some(&u32::MAX)
                        && let Some(l) = label.get_mut(u)
                    {
                        *l = next;
                        stack.push(u);
                    }
                }
            }
            *seen_parts.entry(c).or_insert(0) += 1;
            next += 1;
        }
        split += seen_parts.values().filter(|p| **p > 1).count();
        (label, split)
    }
}

/// The result of [`leiden`].
#[derive(Debug, Clone, PartialEq)]
pub struct Partition {
    /// A community number for every node, from 0, largest community first.
    pub community: Vec<u32>,
    /// Number of communities.
    pub count: usize,
    /// Modularity of the partition at the resolution used.
    pub modularity: f64,
}

/// Settings for [`leiden`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeidenConfig {
    /// Resolution γ: higher gives more, smaller communities. The spec uses 1.0.
    pub resolution: f64,
    /// Seed for the order nodes are visited in and for the refinement's random choices.
    pub seed: u64,
    /// Full passes over the graph; each starts from the last partition. Two or three is plenty.
    pub iterations: usize,
    /// Randomness of the refinement step (θ in the paper); small means close to greedy.
    pub theta: f64,
}

impl Default for LeidenConfig {
    fn default() -> Self {
        Self {
            resolution: 1.0,
            seed: 1,
            iterations: 3,
            theta: 0.01,
        }
    }
}

struct Level {
    graph: WeightedGraph,
    /// Which node of the level below each node of this level stands for (empty at level 0).
    members_of: Vec<Vec<u32>>,
}

/// Finds communities with the Leiden algorithm.
///
/// ```
/// use delu_graph::{LeidenConfig, WeightedGraph, leiden};
/// // Two triangles joined by one edge.
/// let e = [(0,1,1.0),(1,2,1.0),(0,2,1.0),(3,4,1.0),(4,5,1.0),(3,5,1.0),(2,3,1.0)];
/// let g = WeightedGraph::from_edges(6, &e);
/// let p = leiden(&g, &LeidenConfig::default());
/// assert_eq!(p.count, 2);
/// assert_eq!(p.community[0], p.community[2]);
/// assert_ne!(p.community[0], p.community[3]);
/// ```
#[must_use]
pub fn leiden(graph: &WeightedGraph, cfg: &LeidenConfig) -> Partition {
    let n = graph.len();
    let mut rng = Rng::new(cfg.seed);
    let mut community: Vec<u32> = (0..n)
        .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
        .collect();
    for _ in 0..cfg.iterations.max(1) {
        let before = community.clone();
        community = one_pass(graph, &community, cfg, &mut rng);
        if community == before {
            break;
        }
    }
    let (community, _) = graph.split_disconnected(&community);
    finish(graph, &community, cfg.resolution)
}

fn finish(graph: &WeightedGraph, community: &[u32], gamma: f64) -> Partition {
    // Number communities by size, largest first, ties by lowest node.
    let k = community.iter().map(|c| *c as usize + 1).max().unwrap_or(0);
    let mut size = vec![0_usize; k];
    let mut first = vec![usize::MAX; k];
    for (v, c) in community.iter().enumerate() {
        if let Some(s) = size.get_mut(*c as usize) {
            *s += 1;
        }
        if let Some(f) = first.get_mut(*c as usize) {
            *f = (*f).min(v);
        }
    }
    let mut order: Vec<usize> = (0..k)
        .filter(|c| size.get(*c).copied().unwrap_or(0) > 0)
        .collect();
    order.sort_by(|a, b| size[*b].cmp(&size[*a]).then(first[*a].cmp(&first[*b])));
    let mut rank = vec![0_u32; k];
    for (r, c) in order.iter().enumerate() {
        if let Some(x) = rank.get_mut(*c) {
            *x = u32::try_from(r).unwrap_or(u32::MAX);
        }
    }
    let community: Vec<u32> = community
        .iter()
        .map(|c| rank.get(*c as usize).copied().unwrap_or(0))
        .collect();
    let modularity = graph.modularity(&community, gamma);
    Partition {
        count: order.len(),
        community,
        modularity,
    }
}

/// One Leiden iteration over all levels, starting from `start`.
fn one_pass(graph: &WeightedGraph, start: &[u32], cfg: &LeidenConfig, rng: &mut Rng) -> Vec<u32> {
    let n = graph.len();
    let mut levels = vec![Level {
        graph: graph.clone(),
        members_of: Vec::new(),
    }];
    let mut part: Vec<u32> = start.to_vec();
    loop {
        let Some(level) = levels.last() else { break };
        let g = &level.graph;
        move_nodes(g, &mut part, cfg.resolution, rng);
        let communities = part.iter().map(|c| *c as usize + 1).max().unwrap_or(0);
        let used = {
            let mut seen = vec![false; communities];
            for c in &part {
                if let Some(s) = seen.get_mut(*c as usize) {
                    *s = true;
                }
            }
            seen.iter().filter(|s| **s).count()
        };
        if used == g.len() {
            break;
        }
        let refined = refine(g, &part, cfg, rng);
        let (agg, members, agg_part) = aggregate(g, &refined, &part);
        if agg.len() == g.len() {
            break;
        }
        levels.push(Level {
            graph: agg,
            members_of: members,
        });
        part = agg_part;
    }
    // Flatten: a node of the top level carries its community down to the original nodes.
    let mut labels = part;
    for i in (1..levels.len()).rev() {
        let Some(level) = levels.get(i) else { continue };
        let below = levels.get(i - 1).map_or(0, |l| l.graph.len());
        let mut next = vec![0_u32; below];
        for (agg_node, members) in level.members_of.iter().enumerate() {
            let c = labels.get(agg_node).copied().unwrap_or(0);
            for m in members {
                if let Some(x) = next.get_mut(*m as usize) {
                    *x = c;
                }
            }
        }
        labels = next;
    }
    labels.truncate(n);
    labels
}

/// Fast local moving: nodes join the neighbouring community with the best gain, and neighbours
/// of a moved node are looked at again.
fn move_nodes(g: &WeightedGraph, part: &mut [u32], gamma: f64, rng: &mut Rng) {
    let n = g.len();
    let total = g.total_weight();
    if total <= 0.0 {
        return;
    }
    let k = part
        .iter()
        .map(|c| *c as usize + 1)
        .max()
        .unwrap_or(0)
        .max(n);
    let mut comm_strength = vec![0.0_f64; k];
    for v in 0..n {
        if let (Some(c), s) = (part.get(v), g.strength(v))
            && let Some(x) = comm_strength.get_mut(*c as usize)
        {
            *x += s;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut order);
    let mut queue: VecDeque<usize> = order.into();
    let mut queued = vec![true; n];
    let mut weight_to = vec![0.0_f64; k];
    let mut touched: Vec<usize> = Vec::new();
    while let Some(v) = queue.pop_front() {
        if let Some(q) = queued.get_mut(v) {
            *q = false;
        }
        let own = part.get(v).copied().unwrap_or(0) as usize;
        let kv = g.strength(v);
        for (u, w) in g.neighbours(v) {
            let cu = part.get(u).copied().unwrap_or(0) as usize;
            if let Some(x) = weight_to.get_mut(cu) {
                if *x == 0.0 {
                    touched.push(cu);
                }
                *x += w;
            }
        }
        if let Some(s) = comm_strength.get_mut(own) {
            *s -= kv;
        }
        let gain = |c: usize, w: f64, cs: &[f64]| {
            w - gamma * cs.get(c).copied().unwrap_or(0.0) * kv / total
        };
        let mut best = own;
        let mut best_gain = gain(
            own,
            weight_to.get(own).copied().unwrap_or(0.0),
            &comm_strength,
        );
        touched.sort_unstable();
        for &c in &touched {
            let gc = gain(c, weight_to.get(c).copied().unwrap_or(0.0), &comm_strength);
            if gc > best_gain + 1e-12 {
                best_gain = gc;
                best = c;
            }
        }
        if let Some(s) = comm_strength.get_mut(best) {
            *s += kv;
        }
        for c in touched.drain(..) {
            if let Some(x) = weight_to.get_mut(c) {
                *x = 0.0;
            }
        }
        if best != own {
            if let Some(p) = part.get_mut(v) {
                *p = u32::try_from(best).unwrap_or(u32::MAX);
            }
            for (u, _) in g.neighbours(v) {
                let cu = part.get(u).copied().unwrap_or(0) as usize;
                if cu != best && queued.get(u) == Some(&false) {
                    queue.push_back(u);
                    if let Some(q) = queued.get_mut(u) {
                        *q = true;
                    }
                }
            }
        }
    }
}

/// Splits each community into well-connected sub-communities by merging singletons greedily
/// (with a little randomness), never across a community border.
fn refine(g: &WeightedGraph, part: &[u32], cfg: &LeidenConfig, rng: &mut Rng) -> Vec<u32> {
    let n = g.len();
    let total = g.total_weight();
    let gamma = cfg.resolution;
    let m = total / 2.0;
    let mut refined: Vec<u32> = (0..n)
        .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
        .collect();
    let k = part.iter().map(|c| *c as usize + 1).max().unwrap_or(0);
    let mut comm_strength = vec![0.0_f64; k];
    for v in 0..n {
        if let Some(x) = comm_strength.get_mut(part.get(v).copied().unwrap_or(0) as usize) {
            *x += g.strength(v);
        }
    }
    let mut r_strength: Vec<f64> = (0..n).map(|v| g.strength(v)).collect();
    // Weight from each refined community to the rest of its community.
    let mut r_ext: Vec<f64> = (0..n)
        .map(|v| {
            let c = part.get(v).copied();
            g.neighbours(v)
                .filter(|(u, _)| part.get(*u).copied() == c)
                .map(|(_, w)| w)
                .sum()
        })
        .collect();
    let mut r_size = vec![1_usize; n];
    let mut order: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut order);
    let mut weight_to = vec![0.0_f64; n];
    let mut touched: Vec<usize> = Vec::new();
    for v in order {
        if r_size.get(refined.get(v).copied().unwrap_or(0) as usize) != Some(&1) {
            continue;
        }
        let c = part.get(v).copied().unwrap_or(0);
        let kc = comm_strength.get(c as usize).copied().unwrap_or(0.0);
        let kv = g.strength(v);
        let w_to_comm = r_ext.get(v).copied().unwrap_or(0.0);
        if w_to_comm < gamma * kv * (kc - kv) / total - 1e-12 {
            continue;
        }
        for (u, w) in g.neighbours(v) {
            if part.get(u).copied() != Some(c) {
                continue;
            }
            let ru = refined.get(u).copied().unwrap_or(0) as usize;
            if let Some(x) = weight_to.get_mut(ru) {
                if *x == 0.0 {
                    touched.push(ru);
                }
                *x += w;
            }
        }
        touched.sort_unstable();
        let mut candidates: Vec<(usize, f64)> = Vec::new();
        for &r in &touched {
            let rs = r_strength.get(r).copied().unwrap_or(0.0);
            let re = r_ext.get(r).copied().unwrap_or(0.0);
            let connected = re >= gamma * rs * (kc - rs) / total - 1e-12;
            let dq = (weight_to.get(r).copied().unwrap_or(0.0) - gamma * rs * kv / total) / m;
            if connected && dq >= 0.0 && r != v {
                candidates.push((r, dq));
            }
        }
        let chosen = pick(&candidates, cfg.theta, rng);
        if let Some(r) = chosen {
            let wvr = weight_to.get(r).copied().unwrap_or(0.0);
            if let Some(x) = refined.get_mut(v) {
                *x = u32::try_from(r).unwrap_or(u32::MAX);
            }
            if let Some(s) = r_strength.get_mut(r) {
                *s += kv;
            }
            let ext_v = r_ext.get(v).copied().unwrap_or(0.0);
            if let Some(e) = r_ext.get_mut(r) {
                *e += ext_v - 2.0 * wvr;
            }
            if let Some(s) = r_size.get_mut(r) {
                *s += 1;
            }
            if let Some(s) = r_size.get_mut(v) {
                *s = 0;
            }
        }
        for r in touched.drain(..) {
            if let Some(x) = weight_to.get_mut(r) {
                *x = 0.0;
            }
        }
    }
    refined
}

fn pick(candidates: &[(usize, f64)], theta: f64, rng: &mut Rng) -> Option<usize> {
    let best = candidates
        .iter()
        .map(|(_, q)| *q)
        .fold(f64::NEG_INFINITY, f64::max);
    let weights: Vec<f64> = candidates
        .iter()
        .map(|(_, q)| ((q - best) / theta.max(1e-9)).exp())
        .collect();
    let sum: f64 = weights.iter().sum();
    if candidates.is_empty() || sum <= 0.0 || !sum.is_finite() {
        return candidates.first().map(|(r, _)| *r);
    }
    let mut x = rng.unit() * sum;
    for ((r, _), w) in candidates.iter().zip(&weights) {
        if x < *w {
            return Some(*r);
        }
        x -= w;
    }
    candidates.last().map(|(r, _)| *r)
}

/// Collapses the refined communities into nodes. Returns the new graph, the members of each new
/// node (as node numbers of `g`) and the starting partition of the new graph: each new node in
/// the community its members had before refining.
fn aggregate(
    g: &WeightedGraph,
    refined: &[u32],
    part: &[u32],
) -> (WeightedGraph, Vec<Vec<u32>>, Vec<u32>) {
    let n = g.len();
    let mut id = vec![u32::MAX; n.max(refined.iter().map(|r| *r as usize + 1).max().unwrap_or(0))];
    let mut members: Vec<Vec<u32>> = Vec::new();
    let mut agg_part: Vec<u32> = Vec::new();
    for v in 0..n {
        let r = refined.get(v).copied().unwrap_or(0) as usize;
        let slot = id.get(r).copied().unwrap_or(u32::MAX);
        let slot = if slot == u32::MAX {
            let new = u32::try_from(members.len()).unwrap_or(u32::MAX);
            if let Some(x) = id.get_mut(r) {
                *x = new;
            }
            members.push(Vec::new());
            agg_part.push(part.get(v).copied().unwrap_or(0));
            new
        } else {
            slot
        };
        if let Some(m) = members.get_mut(slot as usize) {
            m.push(u32::try_from(v).unwrap_or(u32::MAX));
        }
    }
    let mut edges: Vec<(u32, u32, f64)> = Vec::new();
    for v in 0..n {
        let a = id
            .get(refined.get(v).copied().unwrap_or(0) as usize)
            .copied()
            .unwrap_or(0);
        for (u, w) in g.neighbours(v) {
            if u <= v {
                continue;
            }
            let b = id
                .get(refined.get(u).copied().unwrap_or(0) as usize)
                .copied()
                .unwrap_or(0);
            if a != b {
                edges.push((a, b, w));
            }
        }
    }
    let mut agg = WeightedGraph::from_edges(members.len(), &edges);
    // Strengths must keep the weight of the edges that became internal.
    for (i, m) in members.iter().enumerate() {
        let s: f64 = m.iter().map(|v| g.strength(*v as usize)).sum();
        if let Some(x) = agg.strength.get_mut(i) {
            *x = s;
        }
    }
    (agg, members, agg_part)
}
