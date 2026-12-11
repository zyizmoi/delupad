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
            parents: Vec::new(),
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
fn topo_order(graph: &BTreeMap<String, GraphManifest>) -> Result<Vec<String>, GraphError> {
    for node in graph.values() {
        for parent in &node.parents {
            if !graph.contains_key(parent) {
                return Err(GraphError::MissingParent(parent.clone()));
            }
        }
    }
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut indegree: HashMap<&str, usize> = HashMap::new();
    for (id, node) in graph {
        indegree.insert(id.as_str(), node.parents.len());
        for parent in &node.parents {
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

fn apply_node(
    node: &GraphManifest,
    files: &mut BTreeMap<String, ManifestEntry>,
    roster: &mut Vec<RosterEntry>,
    since_snapshot: &mut usize,
    extra: &mut serde_json::Map<String, serde_json::Value>,
) {
    if let Some(snapshot) = &node.snapshot {
        files.clone_from(&snapshot.files);
        roster.clone_from(&snapshot.roster);
        *since_snapshot = 0;
        extra.clone_from(&snapshot.extra);
    }
    if let Some(delta) = &node.delta {
        for (path, entry) in &delta.upserts {
            files.insert(path.clone(), entry.clone());
        }
        for path in &delta.deletes {
            files.remove(path);
        }
        for (key, value) in &delta.extra {
            extra.insert(key.clone(), value.clone());
        }
        *since_snapshot += 1;
    }
}

/// Folds a whole graph: replays every manifest in topo order. With more
/// than one head the later heads' deltas apply on the earlier snapshot —
/// use [`merge_head_entries`] for the three-way head merge the engine
/// applies before writing files; this fold is for single-head graphs and
/// for computing ancestor snapshots.
///
/// # Errors
/// [`GraphError::MissingParent`] or [`GraphError::Cycle`].
pub fn fold(graph: &BTreeMap<String, GraphManifest>) -> Result<FoldedGraph, GraphError> {
    let order = topo_order(graph)?;
    let mut files = BTreeMap::new();
    let mut roster = Vec::new();
    let mut since_snapshot = 0usize;
    let mut extra = serde_json::Map::new();
    let mut epoch = 0u16;
    for id in &order {
        let Some(node) = graph.get(id) else { continue };
        epoch = epoch.max(node.epoch);
        apply_node(
            node,
            &mut files,
            &mut roster,
            &mut since_snapshot,
            &mut extra,
        );
    }
    let named_as_parent: BTreeSet<&str> = graph
        .values()
        .flat_map(|n| n.parents.iter().map(String::as_str))
        .collect();
    let heads: Vec<String> = graph
        .keys()
        .filter(|id| !named_as_parent.contains(id.as_str()))
        .cloned()
        .collect();
    Ok(FoldedGraph {
        files,
        roster,
        heads,
        epoch,
        since_snapshot,
        extra,
    })
}

/// The snapshot map as of one manifest (its ancestors replayed, itself applied).
///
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
    let mut ancestors: BTreeSet<String> = BTreeSet::new();
    let mut stack = vec![target.to_string()];
    while let Some(id) = stack.pop() {
        if ancestors.insert(id.clone())
            && let Some(node) = graph.get(&id)
        {
            stack.extend(node.parents.iter().cloned());
        }
    }
    let subgraph: BTreeMap<String, GraphManifest> = graph
        .iter()
        .filter(|(id, _)| ancestors.contains(*id))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok(fold(&subgraph)?.files)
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
