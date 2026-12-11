//! The manifest graph fold (§7.4): immutable manifest blobs form a DAG by
//! `parents`; heads are manifests nobody names as a parent. Folding
//! replays the graph in parent-before-child order — snapshots reset the
//! map and roster, deltas apply upserts/deletes — and entry-level merge
//! of divergent heads resolves every path the hashes can decide, listing
//! the rest for content merge by the planner.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::manifest::{DeltaManifest, ManifestEntry, RosterEntry, SnapshotManifest};

/// One decoded manifest in the graph, keyed by its blob id in maps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphManifest {
    /// Parent manifest ids (empty for snapshots).
    pub parents: Vec<String>,
    /// Key epoch.
    pub epoch: u16,
    /// Writer clock, for deterministic replay order.
    pub at: i64,
    /// The snapshot payload, when kind 3.
    pub snapshot: Option<SnapshotManifest>,
    /// The delta payload, when kind 2.
    pub delta: Option<DeltaManifest>,
}

impl GraphManifest {
    /// A snapshot node.
    #[must_use]
    pub fn from_snapshot(snapshot: SnapshotManifest) -> Self {
        Self {
            epoch: snapshot.key_epoch,
            at: snapshot.at,
            parents: snapshot.parents.clone(),
            snapshot: Some(snapshot),
            delta: None,
        }
    }

    /// A delta node.
    #[must_use]
    pub fn from_delta(delta: DeltaManifest) -> Self {
        Self {
            epoch: delta.key_epoch,
            at: delta.at,
            parents: delta.parents.clone(),
            snapshot: None,
            delta: Some(delta),
        }
    }
}

/// Why a fold failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GraphError {
    /// A parent id is not in the graph (fetch it, or the history was cut).
    #[error("missing parent manifest {0}")]
    MissingParent(String),
    /// The parent links cycle.
    #[error("manifest graph has a cycle")]
    Cycle,
    /// A common-ancestor result is unsettled over this graph: the
    /// frontier ids listed may hide a deeper shared ancestor the fold
    /// cannot see — fetch them by id and recompute (prune design A, P2).
    #[error("unsettled common ancestor; refetch frontier manifests: {0:?}")]
    NeedsRefetch(Vec<String>),
}

/// The result of folding every manifest in a graph to one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedGraph {
    /// Reconstructed file map after applying every manifest in order.
    pub files: BTreeMap<String, ManifestEntry>,
    /// Roster from the newest snapshot manifest in the graph.
    pub roster: Vec<RosterEntry>,
    /// Head manifest ids (nobody's parent), sorted.
    pub heads: Vec<String>,
    /// Highest key epoch named anywhere in the graph.
    pub epoch: u16,
    /// Deltas applied since the last snapshot (the §7.4 snapshot trigger).
    pub since_snapshot: usize,
    /// Unknown top-level manifest fields carried forward (§7.4): snapshot
    /// resets them, deltas merge theirs over the carried set. The engine
    /// writes them back on the next manifest it seals.
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn entry_eq(a: &ManifestEntry, b: &ManifestEntry) -> bool {
    a.b == b.b && a.sz == b.sz && a.h == b.h
}

fn entry_map_eq(a: &BTreeMap<String, ManifestEntry>, b: &BTreeMap<String, ManifestEntry>) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(path, entry)| b.get(path).is_some_and(|other| entry_eq(entry, other)))
}

/// Manifest ids in parent-before-child order (deterministic: by `at`, then id).
///
/// A snapshot is a fold base (§7.4, RC1): its parents decide heads and
/// reachability, not replay order, so a snapshot whose parents were
/// pruned locally is satisfied by the snapshot itself and never fails
/// the fold for a missing parent. A delta naming an absent parent is
/// still [`GraphError::MissingParent`].
fn topo_order(graph: &BTreeMap<String, GraphManifest>) -> Result<Vec<String>, GraphError> {
    for node in graph.values() {
        if node.snapshot.is_some() {
            continue;
        }
        for parent in &node.parents {
            if !graph.contains_key(parent) {
                return Err(GraphError::MissingParent(parent.clone()));
            }
        }
    }
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut indegree: HashMap<&str, usize> = HashMap::new();
    for (id, node) in graph {
        // Only parents present in the graph schedule this node; a
        // snapshot's pruned parents are satisfied by the snapshot.
        let present: Vec<&String> = node
            .parents
            .iter()
            .filter(|parent| graph.contains_key(parent.as_str()))
            .collect();
        indegree.insert(id.as_str(), present.len());
        for parent in present {
            children
                .entry(parent.as_str())
                .or_default()
                .push(id.as_str());
        }
    }
    let key = |id: &str| (graph.get(id).map_or(0, |n| n.at), id.to_string());
    let mut ready: Vec<String> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| (*id).to_string())
        .collect();
    ready.sort_by_key(|id| key(id));
    let mut order = Vec::with_capacity(graph.len());
    while let Some(id) = ready.first().cloned() {
        ready.remove(0);
        if let Some(kids) = children.get(id.as_str()) {
            for kid in kids {
                if let Some(degree) = indegree.get_mut(*kid) {
                    *degree -= 1;
                    if *degree == 0 {
                        ready.push((*kid).to_string());
                    }
                }
            }
            ready.sort_by_key(|next| key(next));
        }
        order.push(id);
    }
    if order.len() != graph.len() {
        return Err(GraphError::Cycle);
    }
    Ok(order)
}

/// One manifest's computed snapshot (see §7.4 replay definition).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct NodeSnap {
    files: BTreeMap<String, ManifestEntry>,
    roster: Vec<RosterEntry>,
    epoch: u16,
    since_snapshot: usize,
    extra: serde_json::Map<String, serde_json::Value>,
}

impl NodeSnap {
    fn empty() -> Self {
        Self {
            files: BTreeMap::new(),
            roster: Vec::new(),
            epoch: 0,
            since_snapshot: 0,
            extra: serde_json::Map::new(),
        }
    }
}

/// The structural common ancestor of `heads`: a shared ancestor that is
/// not an ancestor of any other shared ancestor (maximal ones), smallest
/// id breaking ties, `None` when the heads share no ancestor (§7.4
/// revision — clock time and DAG depth never decide).
#[must_use]
pub fn common_ancestor(
    graph: &BTreeMap<String, GraphManifest>,
    heads: &[String],
) -> Option<String> {
    let mut common: Option<BTreeSet<String>> = None;
    for head in heads {
        let reach = reachable_from(graph, std::slice::from_ref(head));
        common = Some(match common {
            None => reach,
            Some(prev) => prev.intersection(&reach).cloned().collect(),
        });
    }
    let common = common?;
    let ancestors_of: BTreeMap<String, BTreeSet<String>> = common
        .iter()
        .map(|id| (id.clone(), reachable_from(graph, std::slice::from_ref(id))))
        .collect();
    common
        .iter()
        .filter(|candidate| {
            !common.iter().any(|other| {
                other != *candidate
                    && ancestors_of
                        .get(other)
                        .is_some_and(|set| set.contains(*candidate))
            })
        })
        .min()
        .cloned()
}

/// Checks a common-ancestor result over a possibly-pruned graph
/// against the frontier rule (prune design A, P2): the frontier is the
/// absent ids named in the reachable sets of `nodes`. A stored result
/// is trusted only when every frontier id lies in its reachable set;
/// `None` is the empty base only when the frontier is empty. An absent
/// result is [`GraphError::MissingParent`]; an unsettled result is
/// [`GraphError::NeedsRefetch`] with the frontier ids not behind it.
fn settled_ancestor(
    graph: &BTreeMap<String, GraphManifest>,
    result: Option<String>,
    nodes: &[String],
) -> Result<Option<String>, GraphError> {
    let reach_all = reachable_from(graph, nodes);
    let frontier: Vec<String> = reach_all
        .iter()
        .filter(|id| !graph.contains_key(*id))
        .cloned()
        .collect();
    match result {
        Some(m) => {
            if !graph.contains_key(&m) {
                return Err(GraphError::MissingParent(m));
            }
            let reach_m = reachable_from(graph, std::slice::from_ref(&m));
            let need: Vec<String> = frontier
                .into_iter()
                .filter(|id| !reach_m.contains(id))
                .collect();
            if need.is_empty() {
                Ok(Some(m))
            } else {
                Err(GraphError::NeedsRefetch(need))
            }
        }
        None => {
            if frontier.is_empty() {
                Ok(None)
            } else {
                Err(GraphError::NeedsRefetch(frontier))
            }
        }
    }
}

/// Computes the snapshots for `targets` by parentage (§7.4 replay):
/// snapshots carry their map, one-parent deltas apply to their parent's
/// snapshot, merge deltas apply to the entry-merge of their parents'
/// snapshots. Topo order only schedules computation; the result is
/// independent of writer clocks and delivery order.
///
/// Bounded work (RC6): a computed snapshot is evicted once its last
/// user (a child, or a merge node that needs it as common ancestor)
/// has been processed — one running map per chain, one per head, and
/// one per common ancestor, never one map per manifest.
fn snapshots_for(
    graph: &BTreeMap<String, GraphManifest>,
    targets: &[String],
) -> Result<BTreeMap<String, NodeSnap>, GraphError> {
    for target in targets {
        if !graph.contains_key(target) {
            return Err(GraphError::MissingParent(target.clone()));
        }
    }
    let order = topo_order(graph)?;
    let last_use = last_use_map(graph, &order);
    let target_set: BTreeSet<&str> = targets.iter().map(String::as_str).collect();
    let mut memo: BTreeMap<String, NodeSnap> = BTreeMap::new();
    for (index, id) in order.iter().enumerate() {
        let Some(node) = graph.get(id) else { continue };
        let snap = if let Some(snapshot) = &node.snapshot {
            NodeSnap {
                files: snapshot.files.clone(),
                roster: snapshot.roster.clone(),
                epoch: node.epoch,
                since_snapshot: 0,
                extra: snapshot.extra.clone(),
            }
        } else if let Some(delta) = &node.delta {
            // Parents are taken in id order, never as listed (RC5/RM8):
            // the entry-merge folds pairwise in that order against the
            // one common ancestor of all parents, and a path both sides
            // changed differently carries the first parent's entry.
            let mut parents_sorted = node.parents.clone();
            parents_sorted.sort();
            parents_sorted.dedup();
            let mut base = match parents_sorted.len() {
                1 => memo
                    .get(&parents_sorted[0])
                    .cloned()
                    .ok_or_else(|| GraphError::MissingParent(parents_sorted[0].clone()))?,
                n if n > 1 => {
                    // Settled frontier rule (design A, P2): an absent or
                    // unsettled ancestor is an error to refetch, never
                    // the empty map.
                    let anc = settled_ancestor(
                        graph,
                        common_ancestor(graph, &parents_sorted),
                        &parents_sorted,
                    )?;
                    let base_files = match &anc {
                        Some(a) => memo
                            .get(a)
                            .ok_or_else(|| GraphError::MissingParent(a.clone()))?
                            .files
                            .clone(),
                        None => BTreeMap::new(),
                    };
                    let first = memo
                        .get(&parents_sorted[0])
                        .cloned()
                        .ok_or_else(|| GraphError::MissingParent(parents_sorted[0].clone()))?;
                    let mut acc = first.files.clone();
                    for parent in &parents_sorted[1..] {
                        let parent_snap = memo
                            .get(parent)
                            .ok_or_else(|| GraphError::MissingParent(parent.clone()))?;
                        acc = merge_head_entries(&base_files, &acc, &parent_snap.files).files;
                    }
                    NodeSnap {
                        files: acc,
                        roster: first.roster.clone(),
                        epoch: node
                            .parents
                            .iter()
                            .filter_map(|p| memo.get(p))
                            .map(|s| s.epoch)
                            .max()
                            .unwrap_or(0),
                        since_snapshot: node
                            .parents
                            .iter()
                            .filter_map(|p| memo.get(p))
                            .map(|s| s.since_snapshot)
                            .max()
                            .unwrap_or(0),
                        extra: first.extra.clone(),
                    }
                }
                _ => NodeSnap::empty(),
            };
            for (path, entry) in &delta.upserts {
                base.files.insert(path.clone(), entry.clone());
            }
            for path in &delta.deletes {
                base.files.remove(path);
            }
            for (key, value) in &delta.extra {
                base.extra.insert(key.clone(), value.clone());
            }
            base.epoch = base.epoch.max(node.epoch);
            base.since_snapshot += 1;
            base
        } else {
            NodeSnap::empty()
        };
        memo.insert(id.clone(), snap);
        // Evict every snapshot whose last user was just processed.
        let evict: Vec<String> = memo
            .keys()
            .filter(|key| {
                !target_set.contains(key.as_str())
                    && last_use.get(key.as_str()).copied().unwrap_or(0) <= index
            })
            .cloned()
            .collect();
        for key in evict {
            memo.remove(&key);
        }
    }
    Ok(targets
        .iter()
        .filter_map(|target| memo.get(target).map(|snap| (target.clone(), snap.clone())))
        .collect())
}

/// Last topo index at which each node's snapshot is read (RC6
/// eviction): a node is read by its children, and merge nodes also
/// read their common ancestor.
fn last_use_map(
    graph: &BTreeMap<String, GraphManifest>,
    order: &[String],
) -> HashMap<String, usize> {
    let mut last_use: HashMap<String, usize> = HashMap::new();
    for (index, id) in order.iter().enumerate() {
        let Some(node) = graph.get(id) else { continue };
        if node.snapshot.is_some() {
            continue;
        }
        let mut parents_sorted = node.parents.clone();
        parents_sorted.sort();
        parents_sorted.dedup();
        if parents_sorted.len() > 1
            && let Some(anc) = common_ancestor(graph, &parents_sorted)
            && graph.contains_key(&anc)
        {
            last_use.insert(anc, index);
        }
        for parent in &parents_sorted {
            last_use.insert(parent.clone(), index);
        }
    }
    last_use
}

/// Folds a whole graph to the snapshot(s) at its heads. With one head
/// that snapshot is the result; with several, heads are entry-merged
/// against their common ancestor (the engine resolves content conflicts
/// between heads before writing files — see `merge_head_entries`).
///
/// # Errors
/// [`GraphError::MissingParent`] or [`GraphError::Cycle`].
pub fn fold(graph: &BTreeMap<String, GraphManifest>) -> Result<FoldedGraph, GraphError> {
    let named_as_parent: BTreeSet<&str> = graph
        .values()
        .flat_map(|n| n.parents.iter().map(String::as_str))
        .collect();
    let heads: Vec<String> = graph
        .keys()
        .filter(|id| !named_as_parent.contains(id.as_str()))
        .cloned()
        .collect();
    // Bounded fold (RC6): compute only head snapshots (plus the common
    // ancestor for the entry-merge), evicting everything else by last
    // use. An empty graph still runs the topo check via snapshots_for.
    let anc = if heads.len() > 1 {
        settled_ancestor(graph, common_ancestor(graph, &heads), &heads)?
    } else {
        None
    };
    let mut targets = heads.clone();
    if let Some(anc_id) = &anc
        && graph.contains_key(anc_id)
        && !targets.contains(anc_id)
    {
        targets.push(anc_id.clone());
    }
    let snaps = snapshots_for(graph, &targets)?;
    let epoch = snaps.values().map(|s| s.epoch).max().unwrap_or(0);
    let Some(first_head) = heads.first() else {
        return Ok(FoldedGraph {
            files: BTreeMap::new(),
            roster: Vec::new(),
            heads,
            epoch,
            since_snapshot: 0,
            extra: serde_json::Map::new(),
        });
    };
    let first = snaps.get(first_head).cloned().unwrap_or_default();
    let mut files = first.files.clone();
    if heads.len() > 1 {
        let base_files = anc
            .as_ref()
            .and_then(|a| snaps.get(a))
            .map_or_else(BTreeMap::new, |s| s.files.clone());
        for head in &heads[1..] {
            if let Some(head_snap) = snaps.get(head) {
                files = merge_head_entries(&base_files, &files, &head_snap.files).files;
            }
        }
    }
    Ok(FoldedGraph {
        files,
        roster: first.roster,
        heads,
        epoch,
        since_snapshot: first.since_snapshot,
        extra: first.extra,
    })
}

/// The snapshot map as of one manifest (by the §7.4 replay definition:
/// snapshot manifests carry their map, deltas apply to their parent's
/// snapshot, merges to the entry-merge of their parents).
/// # Errors
/// [`GraphError::MissingParent`] when `target` is not in the graph, or
/// [`GraphError::Cycle`] if the ancestor subgraph cycles.
pub fn snapshot_at(
    graph: &BTreeMap<String, GraphManifest>,
    target: &str,
) -> Result<BTreeMap<String, ManifestEntry>, GraphError> {
    if !graph.contains_key(target) {
        return Err(GraphError::MissingParent(target.to_string()));
    }
    let snaps = snapshots_for(graph, &[target.to_string()])?;
    Ok(snaps
        .get(target)
        .map_or_else(BTreeMap::new, |s| s.files.clone()))
}

/// Every manifest reachable from `heads` by following parents.
#[must_use]
pub fn reachable_from(
    graph: &BTreeMap<String, GraphManifest>,
    heads: &[String],
) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = heads.to_vec();
    while let Some(id) = stack.pop() {
        if seen.insert(id.clone())
            && let Some(node) = graph.get(&id)
        {
            stack.extend(node.parents.iter().cloned());
        }
    }
    seen
}

/// Entry-level three-way merge of two snapshots against their common
/// ancestor snapshot. Paths both sides changed differently (including
/// delete-vs-edit across heads) come back in `conflicts` with the
/// `ours` entry kept as placeholder; the engine resolves those by
/// content merge (planner) before writing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadMerge {
    /// Merged entries (conflict paths carry the `ours` entry placeholder).
    pub files: BTreeMap<String, ManifestEntry>,
    /// Paths both heads changed differently, needing content merge.
    pub conflicts: Vec<String>,
}

/// Merges `ours` and `theirs` snapshots against `base` at entry level.
#[must_use]
pub fn merge_head_entries(
    base: &BTreeMap<String, ManifestEntry>,
    ours: &BTreeMap<String, ManifestEntry>,
    theirs: &BTreeMap<String, ManifestEntry>,
) -> HeadMerge {
    let all: BTreeSet<&str> = base
        .keys()
        .chain(ours.keys())
        .chain(theirs.keys())
        .map(String::as_str)
        .collect();
    let mut files = BTreeMap::new();
    let mut conflicts = Vec::new();
    for path in &all {
        let (pb, po, pt) = (base.get(*path), ours.get(*path), theirs.get(*path));
        let eq = |a: Option<&ManifestEntry>, b: Option<&ManifestEntry>| match (a, b) {
            (None, None) => true,
            (Some(x), Some(y)) => entry_eq(x, y),
            _ => false,
        };
        let winner = if eq(po, pt) || eq(pt, pb) {
            po
        } else if eq(po, pb) {
            pt
        } else {
            conflicts.push((*path).to_string());
            po
        };
        if let Some(entry) = winner {
            files.insert((*path).to_string(), entry.clone());
        }
    }
    HeadMerge { files, conflicts }
}

/// Whether two entry maps agree on every chunk list, size and hash.
#[must_use]
pub fn entries_equal(
    a: &BTreeMap<String, ManifestEntry>,
    b: &BTreeMap<String, ManifestEntry>,
) -> bool {
    entry_map_eq(a, b)
}

/// Whether two entry maps carry the same content per path (same keys,
/// same content hash per path; chunk lists may differ when two writers
/// uploaded identical bytes under different blob ids). This is the
/// settled-heads equality of §7.4 (RC5/RM3).
#[must_use]
pub fn entries_content_equal(
    a: &BTreeMap<String, ManifestEntry>,
    b: &BTreeMap<String, ManifestEntry>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(path, entry)| b.get(path).is_some_and(|other| entry.h == other.h))
}

/// The snapshot a reader computes without a manifest naming `parents`:
/// for one parent that parent's snapshot; for several, the entry-merge
/// of their snapshots — parents in id order, folded pairwise against
/// the one common ancestor of all of them (§7.4, RC5). A writer diffs
/// its delta against exactly this map, so one code path builds every
/// delta.
///
/// # Errors
/// [`GraphError::MissingParent`] or [`GraphError::Cycle`] from the
/// underlying snapshot computation.
pub fn entry_merge_snapshot(
    graph: &BTreeMap<String, GraphManifest>,
    parents: &[String],
) -> Result<BTreeMap<String, ManifestEntry>, GraphError> {
    let mut sorted = parents.to_vec();
    sorted.sort();
    sorted.dedup();
    match sorted.len() {
        0 => Ok(BTreeMap::new()),
        1 => snapshot_at(graph, &sorted[0]),
        _ => {
            let anc = settled_ancestor(graph, common_ancestor(graph, &sorted), &sorted)?;
            let mut targets = sorted.clone();
            if let Some(anc_id) = &anc
                && graph.contains_key(anc_id)
                && !targets.contains(anc_id)
            {
                targets.push(anc_id.clone());
            }
            let snaps = snapshots_for(graph, &targets)?;
            let base_files = anc
                .as_ref()
                .and_then(|a| snaps.get(a))
                .map_or_else(BTreeMap::new, |s| s.files.clone());
            let mut acc = snaps
                .get(&sorted[0])
                .map_or_else(BTreeMap::new, |s| s.files.clone());
            for parent in &sorted[1..] {
                let parent_files = snaps
                    .get(parent)
                    .map_or_else(BTreeMap::new, |s| s.files.clone());
                acc = merge_head_entries(&base_files, &acc, &parent_files).files;
            }
            Ok(acc)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(hash: &str) -> ManifestEntry {
        ManifestEntry {
            b: vec![format!("blob-{hash}")],
            sz: 3,
            h: hash.to_string(),
            extra: serde_json::Map::new(),
        }
    }

    fn snap(at: i64, files: &[(&str, &str)]) -> GraphManifest {
        GraphManifest::from_snapshot(SnapshotManifest {
            v: 1,
            key_epoch: 1,
            at,
            device: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            device_name: "Laptop".into(),
            parents: Vec::new(),
            files: files
                .iter()
                .map(|(p, h)| ((*p).to_string(), entry(h)))
                .collect(),
            roster: Vec::new(),
            extra: serde_json::Map::new(),
        })
    }

    fn delta(
        at: i64,
        parents: &[&str],
        upserts: &[(&str, &str)],
        deletes: &[&str],
    ) -> GraphManifest {
        GraphManifest::from_delta(DeltaManifest {
            v: 1,
            parents: parents.iter().map(|p| (*p).to_string()).collect(),
            key_epoch: 1,
            at,
            device: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            device_name: "Laptop".into(),
            upserts: upserts
                .iter()
                .map(|(p, h)| ((*p).to_string(), entry(h)))
                .collect(),
            deletes: deletes.iter().map(|p| (*p).to_string()).collect(),
            extra: serde_json::Map::new(),
        })
    }

    #[test]
    fn fold_snapshot_then_deltas() {
        let graph: BTreeMap<String, GraphManifest> = [
            ("m1".into(), snap(1, &[("a.md", "h1"), ("b.md", "hb")])),
            ("m2".into(), delta(2, &["m1"], &[("a.md", "h2")], &[])),
            ("m3".into(), delta(3, &["m2"], &[], &["b.md"])),
        ]
        .into_iter()
        .collect();
        let folded = fold(&graph).unwrap();
        assert_eq!(folded.heads, vec!["m3"]);
        assert_eq!(folded.files.len(), 1);
        assert_eq!(folded.files["a.md"].h, "h2");
        assert_eq!(folded.since_snapshot, 2);
        assert_eq!(snapshot_at(&graph, "m1").unwrap().len(), 2);
    }

    #[test]
    fn fork_heads_merge_at_entry_level() {
        let base = BTreeMap::from([
            ("a.md".to_string(), entry("h1")),
            ("b.md".to_string(), entry("hb")),
        ]);
        let ours = BTreeMap::from([("a.md".to_string(), entry("h-ours"))]);
        let theirs = BTreeMap::from([
            ("a.md".to_string(), entry("h-theirs")),
            ("b.md".to_string(), entry("hb")),
            ("c.md".to_string(), entry("hc")),
        ]);
        let merged = merge_head_entries(&base, &ours, &theirs);
        assert_eq!(merged.conflicts, vec!["a.md"]);
        assert_eq!(merged.files["a.md"].h, "h-ours");
        assert_eq!(merged.files["c.md"].h, "hc");
        assert!(
            !merged.files.contains_key("b.md"),
            "ours deleted b, theirs unchanged: deletion wins"
        );
    }

    #[test]
    fn missing_parent_and_cycle_fail() {
        let graph: BTreeMap<String, GraphManifest> = [("m1".into(), delta(1, &["nope"], &[], &[]))]
            .into_iter()
            .collect();
        assert_eq!(fold(&graph), Err(GraphError::MissingParent("nope".into())));
        let cyclic: BTreeMap<String, GraphManifest> = [
            ("m1".into(), delta(1, &["m2"], &[], &[])),
            ("m2".into(), delta(2, &["m1"], &[], &[])),
        ]
        .into_iter()
        .collect();
        assert_eq!(fold(&cyclic), Err(GraphError::Cycle));
    }
}
