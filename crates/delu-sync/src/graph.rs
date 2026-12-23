//! The manifest graph fold (§7.4): immutable manifest blobs form a DAG by
//! `parents`; heads are manifests nobody names as a parent. Folding
//! replays the graph in parent-before-child order — snapshots reset the
//! map and roster, deltas apply upserts/deletes — and entry-level merge
//! of divergent heads resolves every path the hashes can decide, listing
//! the rest for content merge by the planner.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use delu_crypt::{ChangeRef, HistoryRoot, KeyRecord, hex_decode};

use crate::manifest::{DeltaManifest, ManifestEntry, RosterEntry, SnapshotManifest};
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
    /// Whether what it says is taken ([`judge`]). One that does not count
    /// still holds its place in the graph and says nothing.
    pub counted: bool,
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
            counted: true,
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
            counted: true,
        }
    }

    /// Drops what it says, keeping who signed it and what it builds on.
    pub(crate) fn strip(&mut self) {
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.files.clear();
            snapshot.roster.clear();
            snapshot.extra.clear();
        }
        if let Some(delta) = &mut self.delta {
            delta.upserts.clear();
            delta.deletes.clear();
            delta.extra.clear();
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
/// who a change counts from.
///
/// ```
/// use delu_sync::graph::KeyTrust;
/// assert!(KeyTrust::default().members.is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyTrust {
    /// The epoch of the record `members` is from; 0 with none.
    pub members_epoch: u16,
    /// The devices the newest record handed its key to, and its signer.
    pub members: BTreeSet<[u8; 16]>,
    /// For each removed device, the epoch of the record that removed it and
    /// the last changes of its that record names.
    pub removals: BTreeMap<[u8; 16], (u16, Vec<ChangeRef>)>,
    /// Where the history of that record starts; `None` before any removal.
    pub history: Option<HistoryStart>,
}

impl KeyTrust {
    /// Takes what a believed record says. A later record's word on a device
    /// replaces an earlier one's.
    pub fn take(&mut self, record: &KeyRecord) {
        let epoch = record.epoch();
        if epoch >= self.members_epoch {
            self.members_epoch = epoch;
            self.members = record.members().collect();
            self.history = Some(HistoryStart {
                epoch,
                root: *record.root(),
                signer: record.signer(),
            });
        }
        for gone in record.removed() {
            let held = self.removals.entry(*gone).or_default();
            if epoch >= held.0 {
                let named = record.tips().iter().filter(|tip| tip.signer == *gone);
                *held = (epoch, named.copied().collect());
            }
        }
    }
}

/// The most manifests a [`SeenWalk`] reads before it gives up: past it the
/// device takes the new history as one it has not seen, which keeps both.
const MAX_WALKED: usize = 20_000;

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
}

impl SeenWalk {
    pub(crate) fn new(root: &GraphManifest, synced: &[(String, [u8; 32])]) -> Self {
        let mut walk = Self {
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
            // Heads are no ancestors of one another: nothing below one is asked.
            if self.wanted.get(parent) == Some(&named) {
                self.wanted.remove(parent);
            } else if self.asked.insert((parent.clone(), named)) {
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
    /// leads nowhere.
    pub(crate) fn read(&mut self, named: [u8; 32], node: &GraphManifest) {
        if node.hash == named {
            self.follow(node);
        }
    }

    /// Whether every synced head was reached.
    pub(crate) fn seen(&self) -> bool {
        !self.nothing && self.wanted.is_empty()
    }
}

/// Who a change counts from (§7.2 "Who a change counts from").
#[derive(Debug, Clone, Copy)]
pub struct CountRule<'a> {
    /// The newest key epoch this device holds.
    pub epoch: u16,
    /// Every device known to have been removed.
    pub removed: &'a BTreeSet<[u8; 16]>,
    /// What the key records say.
    pub trust: &'a KeyTrust,
}

/// Marks which manifests count. The one place that decides it (§7.2 "What a
/// removal takes back").
///
/// A device the newest record handed its key to is taken at its word. A removed
/// device's manifest counts only if it was there at the removal: one of its own
/// changes named in the record is it, or builds on it through parents named by
/// hash. Anyone else's counts if it is sealed under the newest key, which a
/// removed device never had: a device that has not heard of a removal yet goes
/// on sealing under the old one, and it is in the record.
pub fn judge(graph: &mut BTreeMap<String, GraphManifest>, rule: CountRule<'_>) {
    let mut vouched: BTreeSet<String> = BTreeSet::new();
    for tip in rule.trust.removals.values().flat_map(|(_, tips)| tips) {
        let id = tip.blob_id.to_string();
        if !graph
            .get(&id)
            .is_some_and(|node| node.hash == tip.hash && node.signer == tip.signer)
        {
            continue;
        }
        let mut built_on = built_on(graph, [id.clone()]);
        built_on.insert(id);
        vouched.extend(
            built_on
                .into_iter()
                .filter(|id| graph.get(id).is_some_and(|node| node.signer == tip.signer)),
        );
    }
    let members = &rule.trust.members;
    for (id, node) in graph.iter_mut() {
        node.counted = if members.contains(&node.signer) {
            true
        } else if rule.removed.contains(&node.signer) {
            vouched.contains(id)
        } else {
            node.epoch >= rule.epoch || members.is_empty()
        };
    }
    refuse_summaries(graph, rule);
}

/// A device that had not heard of a removal writes a snapshot from all it
/// holds, what the removed device did afterwards included, deletions and all.
/// So a snapshot sealed before a removal does not count once it builds on a
/// change that removal refuses. The deltas under it still do, and its writer
/// sends its own work again when it hears.
fn refuse_summaries(graph: &mut BTreeMap<String, GraphManifest>, rule: CountRule<'_>) {
    // The refused changes of removed devices, with the epoch that removed each.
    let refused: BTreeMap<&String, u16> = graph
        .iter()
        .filter(|(_, node)| !node.counted && rule.removed.contains(&node.signer))
        .map(|(id, node)| {
            let removed = rule.trust.removals.get(&node.signer);
            (id, removed.map_or(rule.epoch, |(epoch, _)| *epoch))
        })
        .collect();
    let Some(newest) = refused.values().copied().max() else {
        return;
    };
    let stale: Vec<String> = graph
        .iter()
        .filter(|(_, node)| node.counted && node.snapshot.is_some() && node.epoch < newest)
        .filter(|(id, node)| {
            built_on(graph, [(*id).clone()])
                .iter()
                .any(|below| refused.get(below).is_some_and(|epoch| *epoch > node.epoch))
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in stale {
        if let Some(node) = graph.get_mut(&id) {
            node.counted = false;
        }
    }
}

/// The manifests `from` build on, following only parents that are what they
/// were named as.
fn built_on(
    graph: &BTreeMap<String, GraphManifest>,
    from: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    let mut below = BTreeSet::new();
    let mut stack: Vec<String> = from.into_iter().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = graph.get(&id) else { continue };
        for parent in &node.parents {
            let named = node.parent_hash(parent);
            if graph.get(parent).is_some_and(|p| named == Some(p.hash))
                && below.insert(parent.clone())
            {
                stack.push(parent.clone());
            }
        }
    }
    below
}

/// The last counted changes of each of `signers`: theirs that no other change
/// of theirs builds on. A removal names these, and with them everything those
/// devices had sent.
#[must_use]
pub fn tips_of(
    graph: &BTreeMap<String, GraphManifest>,
    signers: &BTreeSet<[u8; 16]>,
) -> BTreeSet<ChangeRef> {
    let mut tips = BTreeSet::new();
    for signer in signers {
        let theirs: Vec<&String> = graph
            .iter()
            .filter(|(_, node)| node.counted && node.signer == *signer)
            .map(|(id, _)| id)
            .collect();
        let below = built_on(graph, theirs.iter().map(|id| (*id).clone()));
        tips.extend(
            theirs
                .into_iter()
                .filter(|id| !below.contains(*id))
                .filter_map(|id| {
                    Some(ChangeRef {
                        signer: *signer,
                        blob_id: id.parse().ok()?,
                        hash: graph.get(id)?.hash,
                    })
                }),
        );
    }
    tips
}

/// The manifests a fold reads: those that count and everything they, or
/// `targets`, build on. One that does not count and nothing stands on is left
/// out, so it is never a head to publish on.
fn scheduled<'g>(
    graph: &'g BTreeMap<String, GraphManifest>,
    targets: &[String],
) -> BTreeSet<&'g str> {
    let mut live = BTreeSet::new();
    let mut stack: Vec<&str> = graph
        .iter()
        .filter(|(_, node)| node.counted)
        .map(|(id, _)| id.as_str())
        .chain(targets.iter().map(String::as_str))
        .collect();
    while let Some(id) = stack.pop() {
        let Some((id, node)) = graph.get_key_value(id) else {
            continue;
        };
        if live.insert(id.as_str()) {
            stack.extend(node.parents.iter().map(String::as_str));
        }
    }
    live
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
/// still [`GraphError::MissingParent`], and so is a snapshot that does not
/// count.
fn topo_order(
    graph: &BTreeMap<String, GraphManifest>,
    live: &BTreeSet<&str>,
) -> Result<Vec<String>, GraphError> {
    let nodes = || graph.iter().filter(|(id, _)| live.contains(id.as_str()));
    for (_, node) in nodes() {
        if node.snapshot.is_some() && node.counted {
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
    for (id, node) in nodes() {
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
    if order.len() != live.len() {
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
    let order = topo_order(graph, &scheduled(graph, targets))?;
    let last_use = last_use_map(graph, &order);
    let target_set: BTreeSet<&str> = targets.iter().map(String::as_str).collect();
    let mut memo: BTreeMap<String, NodeSnap> = BTreeMap::new();
    for (index, id) in order.iter().enumerate() {
        let Some(node) = graph.get(id) else { continue };
        let snap = if let Some(snapshot) = node.snapshot.as_ref().filter(|_| node.counted) {
            NodeSnap {
                files: snapshot.files.clone(),
                roster: snapshot.roster.clone(),
                epoch: node.epoch,
                since_snapshot: 0,
                extra: snapshot.extra.clone(),
            }
        } else if node.snapshot.is_some() || node.delta.is_some() {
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
            // One that does not count passes its parents' state on.
            if let Some(delta) = node.delta.as_ref().filter(|_| node.counted) {
                for (path, entry) in &delta.upserts {
                    base.files.insert(path.clone(), entry.clone());
                }
                for path in &delta.deletes {
                    base.files.remove(path);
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
            Some(held) => *held = entry,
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
    for parent in &parents_sorted[1..] {
        let parent_snap = memo
            .get(parent)
            .ok_or_else(|| GraphError::MissingParent(parent.clone()))?;
        acc = merge_head_entries(&base_files, &acc, &parent_snap.files).files;
        add_listed(&mut roster, parent_snap.roster.clone());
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
        if node.snapshot.is_some() && node.counted {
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
    let live = scheduled(graph, &[]);
    let named_as_parent: BTreeSet<&str> = graph
        .iter()
        .filter(|(id, _)| live.contains(id.as_str()))
        .flat_map(|(_, n)| n.parents.iter().map(String::as_str))
        .collect();
    let heads: Vec<String> = live
        .iter()
        .filter(|id| !named_as_parent.contains(*id))
        .map(|id| (*id).to_string())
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
    let mut roster = first.roster;
    if heads.len() > 1 {
        let base_files = anc
            .as_ref()
            .and_then(|a| snaps.get(a))
            .map_or_else(BTreeMap::new, |s| s.files.clone());
        for head in &heads[1..] {
            if let Some(head_snap) = snaps.get(head) {
                files = merge_head_entries(&base_files, &files, &head_snap.files).files;
                add_listed(&mut roster, head_snap.roster.clone());
            }
        }
    }
    Ok(FoldedGraph {
        files,
        roster,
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
    use crate::client::{DeviceIdentity, own_roster_entry};
    use x25519_dalek::StaticSecret;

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
            parent_hashes: BTreeMap::new(),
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
        let mut walk = SeenWalk::new(root, &synced);
        while let Some((id, named)) = walk.ask() {
            if let Some(node) = served.get(id.as_str()) {
                walk.read(named, node);
            }
        }
        walk.seen()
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

    const ANN: [u8; 16] = [1; 16];
    const GONE: [u8; 16] = [2; 16];

    fn blob(n: u8) -> String {
        delu_crypt::BlobId::from_bytes([n; 16]).to_string()
    }

    /// A delta `n` by `signer` under `epoch`, writing `<n>.md`, that names its
    /// parents by their hashes.
    fn signed(
        graph: &mut BTreeMap<String, GraphManifest>,
        n: u8,
        signer: [u8; 16],
        epoch: u16,
        parents: &[u8],
    ) {
        let ids: Vec<String> = parents.iter().map(|p| blob(*p)).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let file = format!("{n}.md");
        let mut node =
            delta(i64::from(n), &ids, &[(&file, "h")], &[]).signed(signer, [n; 32], epoch);
        if let Some(delta) = node.delta.as_mut() {
            for parent in parents {
                delta
                    .parent_hashes
                    .insert(blob(*parent), delu_crypt::hex_encode(&[*parent; 32]));
            }
        }
        graph.insert(blob(n), node);
    }

    fn files(graph: &BTreeMap<String, GraphManifest>) -> Vec<String> {
        fold(graph).unwrap().files.into_keys().collect()
    }

    fn after_removal(graph: &mut BTreeMap<String, GraphManifest>, tips: &BTreeSet<ChangeRef>) {
        let trust = KeyTrust {
            members_epoch: 2,
            members: BTreeSet::from([ANN]),
            removals: BTreeMap::from([(GONE, (2, tips.iter().copied().collect()))]),
            history: None,
        };
        judge(
            graph,
            CountRule {
                epoch: 2,
                removed: &BTreeSet::from([GONE]),
                trust: &trust,
            },
        );
    }

    #[test]
    fn a_removed_devices_change_counts_only_up_to_the_named_ones() {
        let mut graph = BTreeMap::new();
        signed(&mut graph, 1, ANN, 1, &[]);
        signed(&mut graph, 2, GONE, 1, &[1]);
        signed(&mut graph, 3, ANN, 1, &[2]);
        signed(&mut graph, 4, GONE, 1, &[3]);
        let tips = tips_of(&graph, &BTreeSet::from([GONE]));
        assert_eq!(
            tips.len(),
            1,
            "its newest is enough: it builds on the other"
        );
        // Written after the removal and passed on, under the old key.
        signed(&mut graph, 5, GONE, 1, &[4]);
        signed(&mut graph, 6, GONE, 2, &[4]);
        after_removal(&mut graph, &tips);
        assert_eq!(files(&graph), ["1.md", "2.md", "3.md", "4.md"]);
        assert_eq!(fold(&graph).unwrap().heads, [blob(4)]);
    }

    #[test]
    fn a_change_that_does_not_count_keeps_its_place_and_says_nothing() {
        let mut graph = BTreeMap::new();
        signed(&mut graph, 1, ANN, 1, &[]);
        signed(&mut graph, 2, GONE, 1, &[1]);
        // A device that has not heard builds on it, under the old key.
        signed(&mut graph, 3, ANN, 1, &[2]);
        after_removal(&mut graph, &BTreeSet::new());
        assert_eq!(files(&graph), ["1.md", "3.md"]);
    }

    #[test]
    fn a_change_from_a_device_the_key_never_reached_does_not_count() {
        let mut graph = BTreeMap::new();
        signed(&mut graph, 1, ANN, 1, &[]);
        signed(&mut graph, 2, [9; 16], 1, &[1]);
        signed(&mut graph, 3, [9; 16], 2, &[1]);
        after_removal(&mut graph, &BTreeSet::new());
        assert_eq!(files(&graph), ["1.md", "3.md"]);
    }

    #[test]
    fn other_bytes_under_a_named_change_bring_nothing_with_them() {
        let mut graph = BTreeMap::new();
        signed(&mut graph, 1, GONE, 1, &[]);
        signed(&mut graph, 2, GONE, 1, &[1]);
        let tips = tips_of(&graph, &BTreeSet::from([GONE]));
        // The removed device signs something else under the first id.
        let mut other = graph[&blob(1)].clone();
        other.hash = [99; 32];
        graph.insert(blob(1), other);
        after_removal(&mut graph, &tips);
        assert_eq!(files(&graph), ["2.md"]);
        // And under the named id itself: nothing of it counts.
        let mut other = graph[&blob(2)].clone();
        other.hash = [98; 32];
        graph.insert(blob(2), other);
        after_removal(&mut graph, &tips);
        assert_eq!(files(&graph), Vec::<String>::new());
    }
}
