//! The manifest graph fold (§7.4): immutable manifest blobs form a DAG by
//! `parents`; heads are manifests nobody names as a parent. Folding
//! replays the graph in parent-before-child order — snapshots reset the
//! map and roster, deltas apply upserts/deletes — and entry-level merge
//! of divergent heads resolves every path the hashes can decide, listing
//! the rest for content merge by the planner.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use delu_crypt::{HistoryRoot, KeyRecord, VaultId, hex_decode};

use crate::manifest::{DeltaManifest, LeftOut, ManifestEntry, RosterEntry, SnapshotManifest};
use crate::rotation::signed_its_wrap_key;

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
    /// The fingerprint of the device that signed it.
    pub signer: [u8; 16],
    /// SHA-256 of its envelope.
    pub hash: [u8; 32],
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
            signer: [0; 16],
            hash: [0; 32],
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
            signer: [0; 16],
            hash: [0; 32],
        }
    }

    /// The node as its envelope says: who signed it, its hash and the key
    /// epoch it was sealed under.
    #[must_use]
    pub const fn signed(mut self, signer: [u8; 16], hash: [u8; 32], epoch: u16) -> Self {
        self.signer = signer;
        self.hash = hash;
        self.epoch = epoch;
        self
    }

    /// The hash it names `parent` by.
    pub(crate) fn parent_hash(&self, parent: &str) -> Option<[u8; 32]> {
        let hashes = match (&self.snapshot, &self.delta) {
            (Some(snapshot), _) => &snapshot.parent_hashes,
            (None, Some(delta)) => &delta.parent_hashes,
            (None, None) => return None,
        };
        <[u8; 32]>::try_from(hex_decode(hashes.get(parent)?).ok()?.as_slice()).ok()
    }
}

/// Where the history of the newest key starts: the root its record names,
/// which every device folds from once it holds that key (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryStart {
    /// The key epoch of the history.
    pub epoch: u16,
    /// The root's id and the hash of its envelope.
    pub root: HistoryRoot,
    /// The fingerprint of the device that signed the record, and so the root.
    pub signer: [u8; 16],
}

impl HistoryStart {
    /// Whether `node` is the root the record names: a whole copy, in the bytes
    /// named, signed by the device that made the removal.
    pub(crate) fn names(&self, node: &GraphManifest) -> bool {
        node.hash == self.root.hash && node.signer == self.signer && node.snapshot.is_some()
    }
}

/// What the key records a device believes say: where the history starts and
/// which devices were removed.
///
/// ```
/// use delu_sync::graph::KeyTrust;
/// assert!(KeyTrust::default().removed.is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyTrust {
    /// Every device a record removed.
    pub removed: BTreeSet<[u8; 16]>,
    /// Those of them a record signed by this device removed: the person's
    /// own, which a server that went back does not undo.
    pub made: BTreeSet<[u8; 16]>,
    /// Where the history of the newest record starts; `None` before any
    /// removal.
    pub history: Option<HistoryStart>,
}

impl KeyTrust {
    /// Takes what a believed record says. `own` is this device's public
    /// signing key: the signer a record names is not proof, its signature is.
    pub fn take(&mut self, record: &KeyRecord, vault_id: VaultId, own: &[u8; 32]) {
        let epoch = record.epoch();
        if self.history.is_none_or(|start| epoch >= start.epoch) {
            self.history = Some(HistoryStart {
                epoch,
                root: *record.root(),
                signer: record.signer(),
            });
        }
        self.removed.extend(record.removed());
        if record.signed_by(vault_id, &[*own]) {
            self.made.extend(record.removed());
        }
    }
}

/// The most manifests a walk of the history reads before it gives up: past it the
/// device takes the new history as one it has not seen, which keeps both.
pub(crate) const MAX_WALKED: usize = 20_000;

/// Whether a new history was made from one holding every head this device had
/// synced (§7.2 "Has seen"): followed from the root's parents, each named by id
/// and hash. The caller reads each manifest asked for; a link that cannot be
/// followed leaves its heads unreached.
#[derive(Debug)]
pub(crate) struct SeenWalk {
    /// The synced heads not reached yet.
    wanted: BTreeMap<String, [u8; 32]>,
    queue: VecDeque<(String, [u8; 32])>,
    asked: BTreeSet<(String, [u8; 32])>,
    /// Nothing was synced, so there is nothing to have seen.
    nothing: bool,
    /// Devices since removed.
    removed: BTreeSet<[u8; 16]>,
    /// Each file this device last synced, by hash.
    held: BTreeMap<String, String>,
    /// Summaries that were not followed.
    refused: BTreeSet<String>,
}

impl SeenWalk {
    pub(crate) fn new(
        root: &GraphManifest,
        synced: &[(String, [u8; 32])],
        removed: &BTreeSet<[u8; 16]>,
        held: BTreeMap<String, String>,
    ) -> Self {
        let mut walk = Self {
            removed: removed.clone(),
            held,
            refused: BTreeSet::new(),
            wanted: synced.iter().cloned().collect(),
            queue: VecDeque::new(),
            asked: BTreeSet::new(),
            nothing: synced.is_empty(),
        };
        walk.follow(root);
        walk
    }

    fn follow(&mut self, node: &GraphManifest) {
        for parent in &node.parents {
            let Some(named) = node.parent_hash(parent) else {
                continue;
            };
            if self.wanted.get(parent) == Some(&named) {
                self.wanted.remove(parent);
            }
            if self.asked.insert((parent.clone(), named)) {
                self.queue.push_back((parent.clone(), named));
            }
        }
    }

    /// The next manifest to read, with the hash it was named by.
    pub(crate) fn ask(&mut self) -> Option<(String, [u8; 32])> {
        if self.wanted.is_empty() || self.asked.len() > MAX_WALKED {
            return None;
        }
        self.queue.pop_front()
    }

    /// Takes the manifest asked for. One that is not what it was named as
    /// leads nowhere. Neither does a summary signed by a device since removed
    /// that lacks a file as this device last synced it: its files need not come
    /// from the changes it names, so naming them proves nothing. A change on
    /// top of others has to be folded on them, and is followed.
    pub(crate) fn read(&mut self, id: &str, named: [u8; 32], node: &GraphManifest) {
        let claimed = node.snapshot.as_ref().is_some_and(|snapshot| {
            self.removed.contains(&node.signer)
                && !self.held.iter().all(|(path, hash)| {
                    snapshot
                        .files
                        .get(path)
                        .is_some_and(|entry| entry.h == *hash)
                })
        });
        if claimed {
            self.refused.insert(id.to_owned());
        } else if node.hash == named {
            self.follow(node);
        }
    }

    /// Whether every synced head was reached.
    pub(crate) fn seen(&self) -> bool {
        !self.nothing && self.wanted.is_empty()
    }

    /// Every manifest the walk was led to: once it has run out without
    /// reaching every head, all the new history was made from. A summary not
    /// followed is left out, so that what it names is still looked at for this
    /// device's own words.
    pub(crate) fn reached(&self) -> BTreeSet<String> {
        self.asked
            .iter()
            .map(|(id, _)| id)
            .filter(|id| !self.refused.contains(*id))
            .cloned()
            .collect()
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
    /// Every device a head's list names (§7.4 "Device lists across heads").
    pub roster: Vec<RosterEntry>,
    /// Head manifest ids (nobody's parent), sorted.
    pub heads: Vec<String>,
    /// Highest key epoch named anywhere in the graph.
    pub epoch: u16,
    /// Deltas applied since the last snapshot (the §7.4 snapshot trigger).
    pub since_snapshot: usize,
    /// The versions left out on the way here (§7.2), from every head.
    pub left_out: LeftOut,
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

/// Takes out of `graph` every change that cannot be folded: one naming a change
/// in `gone`, one in a cycle or built on one, and, once the whole feed has been
/// read (`whole`), a change on top of one that is not there. Each id taken out
/// joins `gone`, so what is built on it goes too.
pub(crate) fn drop_unfoldable(
    graph: &mut BTreeMap<String, GraphManifest>,
    gone: &mut BTreeSet<String>,
    whole: bool,
) {
    loop {
        let mut bad: Vec<String> = graph
            .iter()
            .filter(|(_, node)| {
                node.parents.iter().any(|parent| {
                    gone.contains(parent)
                        || (whole && node.snapshot.is_none() && !graph.contains_key(parent))
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        if bad.is_empty() {
            bad = in_cycles(graph);
        }
        if bad.is_empty() {
            return;
        }
        for id in bad {
            graph.remove(&id);
            gone.insert(id);
        }
    }
}

/// The ids no parent-before-child order can reach: a cycle and all on it.
fn in_cycles(graph: &BTreeMap<String, GraphManifest>) -> Vec<String> {
    let mut waiting: BTreeMap<&str, usize> = BTreeMap::new();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, node) in graph {
        let mut count = 0;
        for parent in node.parents.iter().filter(|p| graph.contains_key(*p)) {
            children.entry(parent).or_default().push(id);
            count += 1;
        }
        waiting.insert(id, count);
    }
    let mut ready: Vec<&str> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    while let Some(id) = ready.pop() {
        waiting.remove(id);
        for child in children.get(id).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(child) {
                *count -= 1;
                if *count == 0 {
                    ready.push(child);
                }
            }
        }
    }
    waiting.into_keys().map(str::to_string).collect()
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
    left_out: LeftOut,
    extra: serde_json::Map<String, serde_json::Value>,
}

impl NodeSnap {
    fn empty() -> Self {
        Self {
            files: BTreeMap::new(),
            roster: Vec::new(),
            epoch: 0,
            since_snapshot: 0,
            left_out: LeftOut::new(),
            extra: serde_json::Map::new(),
        }
    }
}

/// Adds the names of `more` to `named`. Lists join by union: a name too many
/// costs a second copy of a text, one too few loses it.
fn add_left_out(named: &mut LeftOut, more: &LeftOut) {
    for (path, hashes) in more {
        named
            .entry(path.clone())
            .or_default()
            .extend(hashes.iter().cloned());
    }
}

/// The paths of `after` whose names differ from `before`'s, as a change
/// carries them.
pub(crate) fn changed_names(before: &LeftOut, after: &LeftOut) -> LeftOut {
    before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(|path| (path.clone(), after.get(path).cloned().unwrap_or_default()))
        .collect()
}

/// Every hash `path` had on the way from `heads` back to `kept`, which is not
/// among them (§7.2). A branch ends there, at a summary without the path or at
/// a manifest with no parents. The flag is false where a manifest is not in
/// `graph` before its branch ended: what is behind it is not known.
pub(crate) fn versions_since(
    graph: &BTreeMap<String, GraphManifest>,
    heads: &[String],
    path: &str,
    kept: Option<&str>,
) -> (BTreeSet<String>, bool) {
    let mut had = BTreeSet::new();
    let mut whole = true;
    let mut read = BTreeSet::new();
    let mut stack: Vec<&String> = heads.iter().collect();
    while let Some(id) = stack.pop() {
        if !read.insert(id) {
            continue;
        }
        let Some(node) = graph.get(id) else {
            whole = false;
            continue;
        };
        let hash = if let Some(snapshot) = &node.snapshot {
            let Some(entry) = snapshot.files.get(path) else {
                continue;
            };
            Some(&entry.h)
        } else {
            node.delta
                .as_ref()
                .and_then(|delta| delta.upserts.get(path))
                .map(|entry| &entry.h)
        };
        if hash.is_some_and(|hash| Some(hash.as_str()) == kept) {
            continue;
        }
        had.extend(hash.cloned());
        stack.extend(&node.parents);
    }
    (had, whole)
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
        let snap = if let Some(snapshot) = node.snapshot.as_ref() {
            NodeSnap {
                files: snapshot.files.clone(),
                roster: snapshot.roster.clone(),
                epoch: node.epoch,
                since_snapshot: 0,
                left_out: snapshot.left_out.clone(),
                extra: snapshot.extra.clone(),
            }
        } else if node.delta.is_some() {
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
                n if n > 1 => merge_parent_snap(graph, &memo, node, &parents_sorted)?,
                _ => NodeSnap::empty(),
            };
            if let Some(delta) = node.delta.as_ref() {
                for (path, entry) in &delta.upserts {
                    base.files.insert(path.clone(), entry.clone());
                }
                for path in &delta.deletes {
                    base.files.remove(path);
                }
                for (path, hashes) in &delta.left_out {
                    if hashes.is_empty() {
                        base.left_out.remove(path);
                    } else {
                        base.left_out.insert(path.clone(), hashes.clone());
                    }
                }
                for (key, value) in &delta.extra {
                    base.extra.insert(key.clone(), value.clone());
                }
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

/// Adds what a list names to the devices named so far. The one rule for
/// joining device lists (§7.4 "Device lists across heads"): heads are merged
/// with it, and so are the lists a key change reads.
pub(crate) fn add_listed(listed: &mut Vec<RosterEntry>, roster: Vec<RosterEntry>) {
    for entry in roster {
        match listed
            .iter_mut()
            .find(|r| r.ed_pub == entry.ed_pub && r.x25519_pub == entry.x25519_pub)
        {
            // A copy without the device's signature does not take its place.
            Some(held) if signed_its_wrap_key(held) && !signed_its_wrap_key(&entry) => {}
            Some(held) => held.replace_with(entry),
            None => listed.push(entry),
        }
    }
}

/// Entry-merge snapshot for a merge node (design A, P2): parents in id
/// order folded pairwise against their settled common ancestor; an
/// absent or unsettled ancestor is an error to refetch, never empty.
fn merge_parent_snap(
    graph: &BTreeMap<String, GraphManifest>,
    memo: &BTreeMap<String, NodeSnap>,
    node: &GraphManifest,
    parents_sorted: &[String],
) -> Result<NodeSnap, GraphError> {
    let anc = settled_ancestor(
        graph,
        common_ancestor(graph, parents_sorted),
        parents_sorted,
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
    let mut roster = first.roster.clone();
    let mut left_out = first.left_out.clone();
    for parent in &parents_sorted[1..] {
        let parent_snap = memo
            .get(parent)
            .ok_or_else(|| GraphError::MissingParent(parent.clone()))?;
        acc = merge_head_entries(&base_files, &acc, &parent_snap.files).files;
        add_listed(&mut roster, parent_snap.roster.clone());
        add_left_out(&mut left_out, &parent_snap.left_out);
    }
    Ok(NodeSnap {
        files: acc,
        roster,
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
        left_out,
        extra: first.extra.clone(),
    })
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
            left_out: LeftOut::new(),
            extra: serde_json::Map::new(),
        });
    };
    let first = snaps.get(first_head).cloned().unwrap_or_default();
    let mut files = first.files.clone();
    let mut roster = first.roster;
    let mut left_out = first.left_out;
    if heads.len() > 1 {
        let base_files = anc
            .as_ref()
            .and_then(|a| snaps.get(a))
            .map_or_else(BTreeMap::new, |s| s.files.clone());
        for head in &heads[1..] {
            if let Some(head_snap) = snaps.get(head) {
                files = merge_head_entries(&base_files, &files, &head_snap.files).files;
                add_listed(&mut roster, head_snap.roster.clone());
                add_left_out(&mut left_out, &head_snap.left_out);
            }
        }
    }
    Ok(FoldedGraph {
        files,
        roster,
        heads,
        epoch,
        since_snapshot: first.since_snapshot,
        left_out,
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
            let mut entry = entry.clone();
            // One note, or two joined to one: the ids of both.
            if let (Some(ours), Some(theirs)) = (po, pt)
                && ours.same_note(theirs)
            {
                entry.n = ours.n.union(&theirs.n).copied().collect();
            }
            files.insert((*path).to_string(), entry);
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
    join_heads(graph, parents).map(|(files, _)| files)
}

/// What [`entry_merge_snapshot`] computes, with the parents it holds every
/// change of: a parent that changed a path otherwise than one before it lost
/// that change.
pub(crate) fn join_heads(
    graph: &BTreeMap<String, GraphManifest>,
    parents: &[String],
) -> Result<(BTreeMap<String, ManifestEntry>, Vec<String>), GraphError> {
    let mut sorted = parents.to_vec();
    sorted.sort();
    sorted.dedup();
    match sorted.len() {
        0 => Ok((BTreeMap::new(), sorted)),
        1 => Ok((snapshot_at(graph, &sorted[0])?, sorted)),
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
            let mut whole = vec![sorted[0].clone()];
            for parent in &sorted[1..] {
                let parent_files = snaps
                    .get(parent)
                    .map_or_else(BTreeMap::new, |s| s.files.clone());
                let merged = merge_head_entries(&base_files, &acc, &parent_files);
                if merged.conflicts.is_empty() {
                    whole.push(parent.clone());
                }
                acc = merged.files;
            }
            Ok((acc, whole))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{DeviceIdentity, own_roster_entry};
    use x25519_dalek::StaticSecret;

    fn entry(hash: &str) -> ManifestEntry {
        ManifestEntry {
            b: vec![format!("blob-{hash}")],
            sz: 3,
            h: hash.to_string(),
            n: std::collections::BTreeSet::new(),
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
            parent_hashes: BTreeMap::new(),
            files: files
                .iter()
                .map(|(p, h)| ((*p).to_string(), entry(h)))
                .collect(),
            roster: Vec::new(),
            left_out: crate::manifest::LeftOut::new(),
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
            parent_hashes: BTreeMap::new(),
            key_epoch: 1,
            at,
            device: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            device_name: "Laptop".into(),
            upserts: upserts
                .iter()
                .map(|(p, h)| ((*p).to_string(), entry(h)))
                .collect(),
            deletes: deletes.iter().map(|p| (*p).to_string()).collect(),
            left_out: crate::manifest::LeftOut::new(),
            extra: serde_json::Map::new(),
        })
    }

    /// `node` under the hash `own`, naming each parent by the hash given.
    fn linked(mut node: GraphManifest, own: u8, parents: &[(&str, u8)]) -> GraphManifest {
        let hashes: BTreeMap<String, String> = parents
            .iter()
            .map(|(id, hash)| ((*id).to_string(), delu_crypt::hex_encode(&[*hash; 32])))
            .collect();
        node.hash = [own; 32];
        node.parents = hashes.keys().cloned().collect();
        if let Some(snapshot) = &mut node.snapshot {
            snapshot.parent_hashes = hashes;
        } else if let Some(delta) = &mut node.delta {
            delta.parent_hashes = hashes;
        }
        node
    }

    /// Follows `root` over what `served` holds, for a device that had synced
    /// `synced`.
    fn walked(
        root: &GraphManifest,
        synced: &[(&str, u8)],
        served: &BTreeMap<&str, GraphManifest>,
    ) -> bool {
        let synced: Vec<(String, [u8; 32])> = synced
            .iter()
            .map(|(id, hash)| ((*id).to_string(), [*hash; 32]))
            .collect();
        let mut walk = SeenWalk::new(root, &synced, &BTreeSet::new(), BTreeMap::new());
        while let Some((id, named)) = walk.ask() {
            if let Some(node) = served.get(id.as_str()) {
                walk.read(&id, named, node);
            }
        }
        walk.seen()
    }

    /// A change that is gone takes what is built on it, and so does a cycle.
    /// A delta on a parent that is not there goes once the whole feed was read;
    /// a summary stands without its parents.
    #[test]
    fn what_cannot_be_folded_is_left_out_with_what_is_built_on_it() {
        let graph = || {
            BTreeMap::from([
                ("root".to_string(), snap(1, &[])),
                ("on-gone".to_string(), delta(2, &["gone"], &[], &[])),
                ("on-that".to_string(), delta(3, &["on-gone"], &[], &[])),
                ("round".to_string(), delta(4, &["about"], &[], &[])),
                ("about".to_string(), delta(5, &["round"], &[], &[])),
                ("early".to_string(), delta(6, &["not-read"], &[], &[])),
                ("good".to_string(), delta(7, &["root"], &[], &[])),
            ])
        };
        for (whole, kept) in [
            (false, &["early", "good", "root"][..]),
            (true, &["good", "root"][..]),
        ] {
            let mut left = graph();
            let mut gone = BTreeSet::from(["gone".to_string()]);
            drop_unfoldable(&mut left, &mut gone, whole);
            assert_eq!(left.keys().collect::<Vec<_>>(), kept, "{whole}");
            assert!(gone.contains("on-that") && gone.contains("round"));
            if let Err(e) = fold(&left) {
                assert!(!whole, "{e}");
            }
        }
    }

    #[test]
    fn a_removed_devices_summary_counts_only_when_it_holds_what_was_synced() {
        // x, then a summary by device 7 naming it, then the root.
        let summary = |files: &[(&str, &str)]| {
            let mut node = linked(snap(2, files), 2, &[("x", 1)]);
            node.signer = [7; 16];
            node
        };
        let root = linked(snap(3, &[]), 3, &[("y", 2)]);
        let removed = BTreeSet::from([[7; 16]]);
        let held = BTreeMap::from([("a.md".to_string(), "h1".to_string())]);
        let walk_over = |node: GraphManifest| {
            let mut walk = SeenWalk::new(&root, &[("x".into(), [1; 32])], &removed, held.clone());
            let (id, named) = walk.ask().expect("the summary");
            walk.read(&id, named, &node);
            (walk.seen(), walk.reached())
        };
        // It holds the file as synced: following it says nothing new.
        let (seen, _) = walk_over(summary(&[("a.md", "h1")]));
        assert!(seen);
        // It lacks it: naming x proves nothing, and what is under it is still
        // looked at for this device's own words.
        for files in [&[][..], &[("a.md", "h2")]] {
            let (seen, reached) = walk_over(summary(files));
            assert!(!seen);
            assert!(!reached.contains("y"), "{reached:?}");
        }
    }

    #[test]
    fn a_new_history_has_seen_only_what_its_links_reach() {
        // x, then y, then the root.
        let y = linked(delta(2, &[], &[], &[]), 2, &[("x", 1)]);
        let root = linked(snap(3, &[]), 3, &[("y", 2)]);
        let served = BTreeMap::from([("y", y.clone())]);
        assert!(walked(&root, &[("x", 1)], &served));
        // Its own parent needs no read.
        assert!(walked(&root, &[("y", 2)], &BTreeMap::new()));
        // Missing, so what is below it is not reached.
        assert!(!walked(&root, &[("x", 1)], &BTreeMap::new()));
        // Other bytes under the same id.
        let other = linked(delta(2, &[], &[], &[]), 9, &[("x", 1)]);
        assert!(!walked(&root, &[("x", 1)], &BTreeMap::from([("y", other)])));
        // A link naming other bytes than were synced.
        let bent = linked(delta(2, &[], &[], &[]), 2, &[("x", 7)]);
        assert!(!walked(&root, &[("x", 1)], &BTreeMap::from([("y", bent)])));
        // Every head, or not seen.
        assert!(!walked(&root, &[("x", 1), ("z", 4)], &served));
        // Nothing synced is nothing seen.
        assert!(!walked(&root, &[], &served));
    }

    #[test]
    fn a_root_is_only_the_copy_its_record_names() {
        let mut root = snap(1, &[]);
        root.hash = [3; 32];
        root.signer = [5; 16];
        let start = HistoryStart {
            epoch: 2,
            root: HistoryRoot {
                blob_id: delu_crypt::BlobId::from_bytes([1; 16]),
                hash: [3; 32],
            },
            signer: [5; 16],
        };
        assert!(start.names(&root));
        let mut signed_by_another = root.clone();
        signed_by_another.signer = [6; 16];
        assert!(!start.names(&signed_by_another));
        let mut other_bytes = root.clone();
        other_bytes.hash = [4; 32];
        assert!(!start.names(&other_bytes));
        let mut a_change = delta(1, &[], &[], &[]);
        a_change.hash = root.hash;
        a_change.signer = root.signer;
        assert!(!start.names(&a_change));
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
    fn heads_and_the_merge_of_them_list_every_device_either_names() {
        let device = |n: u8| {
            let identity = DeviceIdentity {
                signing: ed25519_dalek::SigningKey::from_bytes(&[n; 32]),
                x_secret: StaticSecret::from([n; 32]),
            };
            own_roster_entry(&identity, "Device")
        };
        let listing = |roster: Vec<RosterEntry>| {
            let mut node = snap(2, &[]);
            node.parents = vec!["m1".into()];
            if let Some(snapshot) = node.snapshot.as_mut() {
                snapshot.parents = vec!["m1".into()];
                snapshot.roster = roster;
            }
            node
        };
        // A copy of the first device's entry without its own signature.
        let mut unsigned = device(1);
        unsigned.wrap_sig.clear();
        let every = BTreeMap::from([1, 2, 3].map(|n| (device(n).fingerprint, device(n))));
        let named = |graph: &BTreeMap<String, GraphManifest>| {
            let roster = fold(graph).unwrap().roster;
            assert_eq!(roster.len(), every.len(), "{roster:?}");
            let listed: BTreeMap<_, _> = roster
                .into_iter()
                .map(|entry| (entry.fingerprint.clone(), entry))
                .collect();
            assert_eq!(listed, every);
        };
        // Whichever head sorts first.
        for (one, other) in [("m2", "m3"), ("m3", "m2")] {
            let mut graph = BTreeMap::from([
                ("m1".to_string(), snap(1, &[])),
                (one.to_string(), listing(vec![device(1), device(2)])),
                (
                    other.to_string(),
                    listing(vec![unsigned.clone(), device(3)]),
                ),
            ]);
            named(&graph);
            graph.insert("m4".into(), delta(3, &["m2", "m3"], &[], &[]));
            named(&graph);
        }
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

    fn hashes(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(|h| (*h).to_string()).collect()
    }

    fn since(
        graph: &BTreeMap<String, GraphManifest>,
        head: &str,
        kept: Option<&str>,
    ) -> (BTreeSet<String>, bool) {
        versions_since(graph, &[head.to_string()], "a.md", kept)
    }

    /// Every version on every branch back to the one kept, which is not among
    /// them; a deletion does not end a branch.
    #[test]
    fn versions_since_collects_back_to_the_kept_one() {
        let graph = BTreeMap::from([
            ("r".to_string(), snap(1, &[("a.md", "v1")])),
            ("b".into(), delta(2, &["r"], &[("a.md", "v2")], &[])),
            ("c".into(), delta(3, &["b"], &[("a.md", "v3")], &[])),
            ("d".into(), delta(4, &["b"], &[], &["a.md"])),
            ("m".into(), delta(5, &["c", "d"], &[], &[])),
            ("e".into(), delta(6, &["m"], &[("a.md", "v4")], &[])),
        ]);
        assert_eq!(
            since(&graph, "e", Some("v1")),
            (hashes(&["v2", "v3", "v4"]), true)
        );
        assert_eq!(
            since(&graph, "e", Some("v2")),
            (hashes(&["v3", "v4"]), true)
        );
        assert_eq!(since(&graph, "e", Some("v4")), (hashes(&[]), true));
        assert_eq!(
            since(&graph, "e", None),
            (hashes(&["v1", "v2", "v3", "v4"]), true)
        );
    }

    /// A branch ends at a summary without the path, and at a manifest with no
    /// parents. A parent that is not there leaves what is behind untold.
    #[test]
    fn versions_since_says_when_it_cannot_tell() {
        let mut graph = BTreeMap::from([
            ("r".to_string(), snap(1, &[])),
            ("b".into(), delta(2, &["r"], &[("a.md", "v1")], &[])),
        ]);
        graph.get_mut("r").unwrap().parents = vec!["gone".into()];
        assert_eq!(since(&graph, "b", None), (hashes(&["v1"]), true));
        let mut summary = snap(3, &[("a.md", "v3")]);
        summary.parents = vec!["gone".into()];
        graph.insert("s".into(), summary);
        assert_eq!(since(&graph, "s", Some("v1")), (hashes(&["v3"]), false));
        assert_eq!(since(&graph, "s", Some("v3")), (hashes(&[]), true));
    }

    proptest::proptest! {
        /// The names a list leaves out do not depend on the ids or clocks the
        /// manifests happen to have, so on no order of delivery.
        #[test]
        fn the_fold_names_the_same_versions_whatever_the_order(
            steps in proptest::collection::vec(
                (0usize..8, 0usize..8, 0u8..3, proptest::collection::vec((0u8..3, 0u8..4), 0..3)),
                1..8,
            ),
            order in proptest::collection::vec(0u32..1000, 16),
        ) {
            let named = |list: &[(u8, u8)]| {
                let mut out = LeftOut::new();
                for (path, hash) in list {
                    let set = out.entry(format!("{path}.md")).or_default();
                    // Hash 0 stands for a change that clears the path's names.
                    if *hash > 0 {
                        set.insert(format!("v{hash}"));
                    }
                }
                out
            };
            let build = |id: &dyn Fn(usize) -> String, at: &dyn Fn(usize) -> i64| {
                let mut graph = BTreeMap::from([(id(0), snap(at(0), &[]))]);
                for (step, (one, two, kind, list)) in steps.iter().enumerate() {
                    let n = step + 1;
                    let mut parents = vec![id(one % n)];
                    if *kind == 1 && two % n != one % n {
                        parents.push(id(two % n));
                    }
                    let parents: Vec<&str> = parents.iter().map(String::as_str).collect();
                    let node = if *kind == 2 {
                        let mut node = snap(at(n), &[]);
                        node.parents = vec![parents[0].into()];
                        let mut list = named(list);
                        list.retain(|_, set| !set.is_empty());
                        node.snapshot.as_mut().unwrap().left_out = list;
                        node
                    } else {
                        let mut node = delta(at(n), &parents, &[], &[]);
                        node.delta.as_mut().unwrap().left_out = named(list);
                        node
                    };
                    graph.insert(id(n), node);
                }
                fold(&graph).expect("folds").left_out
            };
            let plain = build(&|n| format!("{n:02}"), &|n| i64::try_from(n).unwrap());
            let shuffled = build(
                &|n| format!("{:03}-{n:02}", order[n]),
                &|n| i64::from(order[15 - n]),
            );
            proptest::prop_assert_eq!(plain, shuffled);
        }
    }
}
