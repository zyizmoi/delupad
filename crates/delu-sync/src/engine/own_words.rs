//! What a device does when the history a removal started had not seen its
//! copy: it puts back what it wrote itself (§7.2 "Your own words").

use std::collections::{BTreeMap, BTreeSet};

use delu_crypt::{BlobId, hex_decode};
use delu_ports::{PortError, RandomSource, Vault, VaultPath};

use super::{EngineError, HistoryHook, SyncEngine, sealed_key};
use crate::client::ClientError;
use crate::graph::{GraphManifest, MAX_WALKED, SeenWalk};
use crate::manifest::ManifestEntry;
use crate::planner::lines;
use crate::strategy::{MergeStrategy, classify, conflict_copy_name, is_own_file};

/// The most names tried for one copy.
const COPY_NAMES: usize = 100;

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// A manifest of the history this device was on: its kept copy, else the
    /// server's. `None` when it is gone, too new to read, or not the bytes
    /// `named`. A copy fetched here is kept, so that a try the server's read
    /// limit cuts short gets further the next time, and listed in `fetched`.
    async fn read_old(
        &mut self,
        id: &str,
        named: [u8; 32],
        fetched: &mut Vec<String>,
    ) -> Result<Option<GraphManifest>, EngineError> {
        let Ok(blob_id) = id.parse::<BlobId>() else {
            return Ok(None);
        };
        let vault_id = self.session.vault_id;
        let key = sealed_key(vault_id, id);
        let sealed = if let Some(sealed) = self.state_store.get(&key).await? {
            sealed
        } else {
            let path = format!("/v1/vaults/{vault_id}/blobs/{blob_id}");
            match self.signed_get(&path).await {
                Ok(bytes) => {
                    if !matches!(self.check_arrived(blob_id, &bytes), Ok(true)) {
                        return Ok(None);
                    }
                    self.state_store.put(&key, &bytes).await?;
                    fetched.push(id.to_string());
                    bytes
                }
                Err(EngineError::Client(ClientError::Rejected { status: 404, .. })) => {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
        };
        Ok(self
            .decode_manifest(blob_id, &sealed)
            .ok()
            .filter(|node| node.hash == named))
    }

    /// Whether the new history was made from one holding all this device had
    /// synced, read by id and hash (§7.2 "Has seen"): `None` when it was.
    /// Otherwise every change the new history was made from that could be
    /// found. A manifest that is missing, or not what it was named as, leads
    /// nowhere.
    pub(super) async fn unseen_by(
        &mut self,
        root: &GraphManifest,
        synced: &[(String, String)],
        held: &BTreeMap<String, ManifestEntry>,
        graph: &BTreeMap<String, GraphManifest>,
    ) -> Result<Option<BTreeSet<String>>, EngineError> {
        let held = held
            .iter()
            .filter(|(_, entry)| !entry.h.is_empty())
            .map(|(path, entry)| (path.clone(), entry.h.clone()))
            .collect();
        let removed = &self.session.trust.removed;
        let mut walk = SeenWalk::new(root, &named(synced), removed, held);
        let mut fetched = Vec::new();
        while let Some((id, hash)) = walk.ask() {
            if let Some(node) = self.read_old(&id, hash, &mut fetched).await? {
                walk.read(&id, hash, &node);
            }
        }
        fetched.retain(|id| !graph.contains_key(id));
        self.forget_copies(&fetched).await?;
        Ok((!walk.seen()).then(|| walk.reached()))
    }

    /// What this device held that the new history was not made from
    /// (`reached` is all it was made from), read back from what was last
    /// synced.
    pub(super) async fn held_unseen(
        &mut self,
        synced: &[(String, String)],
        reached: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, GraphManifest>, EngineError> {
        let mut unseen: BTreeMap<String, GraphManifest> = BTreeMap::new();
        let mut queue = named(synced);
        let mut fetched = Vec::new();
        while let Some((id, hash)) = queue.pop() {
            if reached.contains(&id) || unseen.contains_key(&id) || unseen.len() >= MAX_WALKED {
                continue;
            }
            let Some(node) = self.read_old(&id, hash, &mut fetched).await? else {
                continue;
            };
            queue.extend(
                node.parents
                    .iter()
                    .filter_map(|parent| Some((parent.clone(), node.parent_hash(parent)?))),
            );
            unseen.insert(id, node);
        }
        self.forget_copies(&fetched).await?;
        Ok(unseen)
    }

    /// Puts back, beside its note, each version this device wrote that a
    /// removed device's change among `unseen` was made on top of. Nothing is
    /// written over. Says whether anything was put back.
    ///
    /// The copies are ordinary local files, so the next scan sends them.
    pub(super) async fn put_back_own_words(
        &mut self,
        root: &GraphManifest,
        unseen: &BTreeMap<String, GraphManifest>,
    ) -> Result<bool, EngineError> {
        let own = self.session.identity.fingerprint();
        let versions = own_versions_under_removed(unseen, &own, &self.session.trust.removed);
        self.write_beside(root, versions).await
    }

    /// Writes each of `versions` of a note as a copy beside it, when it holds
    /// a line more often than the note here, the new history's note and each
    /// earlier copy do.
    async fn write_beside(
        &mut self,
        root: &GraphManifest,
        versions: Vec<(String, ManifestEntry)>,
    ) -> Result<bool, EngineError> {
        let mut held: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let mut wrote = false;
        for (path, entry) in versions {
            let Ok(note) = VaultPath::new(&path) else {
                continue;
            };
            let Some(version) = self.old_text(&path, &entry).await? else {
                continue;
            };
            if !held.contains_key(&path) {
                let mut have = BTreeMap::new();
                match self.vault.read(&note).await {
                    Ok(bytes) => {
                        take_in(&mut have, &String::from_utf8_lossy(&bytes));
                    }
                    Err(PortError::NotFound(_)) => {}
                    Err(error) => return Err(error.into()),
                }
                let new = root.snapshot.as_ref().and_then(|s| s.files.get(&path));
                if let Some(new) = new
                    && let Some(text) = self.old_text(&path, new).await?
                {
                    take_in(&mut have, &text);
                }
                held.insert(path.clone(), have);
            }
            let have = held.entry(path.clone()).or_default();
            if !take_in(have, &version) {
                continue;
            }
            wrote |= self.write_copy(&path, version.as_bytes()).await?;
        }
        Ok(wrote)
    }

    /// The text of a version of `path`; `None` when no copy of it is left.
    async fn old_text(
        &mut self,
        path: &str,
        entry: &ManifestEntry,
    ) -> Result<Option<String>, EngineError> {
        let bytes = match self.base_text(&entry.h).await? {
            Some(bytes) => bytes,
            None => match self.fetch_entry_text(path, entry).await {
                Ok(bytes) => bytes,
                Err(
                    EngineError::BadState
                    | EngineError::BlobHashMismatch { .. }
                    | EngineError::MissingContent { .. }
                    | EngineError::Crypto(_)
                    | EngineError::Client(ClientError::Rejected { status: 404, .. }),
                ) => return Ok(None),
                Err(error) => return Err(error),
            },
        };
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// Writes `bytes` under a free conflict-copy name beside `path`. One
    /// already there with the same bytes counts: a try cut short has made it.
    async fn write_copy(&mut self, path: &str, bytes: &[u8]) -> Result<bool, EngineError> {
        let date = self.today();
        let mut device = self.config.device_name.clone();
        for n in 2..COPY_NAMES {
            let name = conflict_copy_name(path, &device, &date);
            let copy = VaultPath::new(&name).map_err(|_| EngineError::BadState)?;
            match self.vault.write_if_unchanged(&copy, "", bytes).await {
                Ok(()) => return Ok(true),
                Err(PortError::Changed(_)) => {
                    if self.vault.read(&copy).await? == bytes {
                        return Ok(true);
                    }
                }
                Err(error) => return Err(error.into()),
            }
            device = format!("{} {n}", self.config.device_name);
        }
        Err(EngineError::BadState)
    }
}

/// Counts the lines of `text` into `have`, which holds how often a line stands
/// in the text that has it most. Says whether `text` has one more often.
fn take_in(have: &mut BTreeMap<String, usize>, text: &str) -> bool {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in lines(text) {
        *counts.entry(line).or_default() += 1;
    }
    let mut more = false;
    for (line, count) in counts {
        let held = have.entry(line.to_owned()).or_default();
        if count > *held {
            *held = count;
            more = true;
        }
    }
    more
}

/// Rule 3, for a copy the new history had not seen: every entry of `base` that
/// `files` does not hold as it is loses its text, not its note, so those paths
/// are treated as when joining. Returns each of them with the hash it had.
pub(super) fn drop_unseen_base(
    base: &mut BTreeMap<String, ManifestEntry>,
    files: Option<&BTreeMap<String, ManifestEntry>>,
) -> Vec<(String, String)> {
    let mut dropped = Vec::new();
    for (path, entry) in base {
        let same = files
            .and_then(|files| files.get(path))
            .is_some_and(|there| there.h == entry.h);
        if !same && !entry.h.is_empty() {
            dropped.push((path.clone(), entry.h.clone()));
            entry.lose_text();
            // Nothing at its path in a history this copy had not seen: its id would read
            // as a move made there.
            if files.is_none_or(|files| !files.contains_key(path)) {
                entry.n.clear();
            }
        }
    }
    dropped
}

/// The ids and envelope hashes a device saved of what it last synced.
fn named(synced: &[(String, String)]) -> Vec<(String, [u8; 32])> {
    synced
        .iter()
        .filter_map(|(id, hash)| {
            let hash = <[u8; 32]>::try_from(hex_decode(hash).ok()?.as_slice()).ok()?;
            Some((id.clone(), hash))
        })
        .collect()
}

/// For every note a removed device changed among `unseen`, the newest version
/// `own` had written under that change: what the change may have cut from.
/// Newest first.
fn own_versions_under_removed(
    unseen: &BTreeMap<String, GraphManifest>,
    own: &[u8; 16],
    removed: &BTreeSet<[u8; 16]>,
) -> Vec<(String, ManifestEntry)> {
    let notes = |path: &str| classify(path) == MergeStrategy::Markdown3Way && !is_own_file(path);
    let mine: BTreeSet<&str> = unseen
        .values()
        .filter(|node| node.signer == *own)
        .filter_map(|node| node.delta.as_ref())
        .flat_map(|delta| delta.upserts.keys())
        .map(String::as_str)
        .filter(|path| notes(path))
        .collect();
    // Children before parents: what a removed device changed is looked for
    // below the change.
    let mut children: BTreeMap<&str, usize> = BTreeMap::new();
    for parent in unseen.values().flat_map(|node| &node.parents) {
        *children.entry(parent.as_str()).or_default() += 1;
    }
    let mut ready: Vec<&str> = unseen
        .keys()
        .map(String::as_str)
        .filter(|id| !children.contains_key(id))
        .collect();
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut found = Vec::new();
    while let Some(id) = ready.pop() {
        let Some(node) = unseen.get(id) else {
            continue;
        };
        let mut below = wanted.remove(id).unwrap_or_default();
        if removed.contains(&node.signer) {
            if let Some(delta) = &node.delta {
                below.extend(
                    delta
                        .upserts
                        .keys()
                        .chain(&delta.deletes)
                        .filter_map(|path| mine.get(path.as_str()).copied()),
                );
            } else {
                below.extend(mine.iter().copied());
            }
        } else if node.signer == *own
            && let Some(delta) = &node.delta
        {
            for (path, entry) in &delta.upserts {
                if below.remove(path.as_str()) {
                    found.push((node.at, id, path.clone(), entry.clone()));
                }
            }
        }
        for parent in &node.parents {
            let Some(count) = children.get_mut(parent.as_str()) else {
                continue;
            };
            wanted
                .entry(parent.as_str())
                .or_default()
                .extend(below.iter().copied());
            *count -= 1;
            if *count == 0 {
                ready.push(parent.as_str());
            }
        }
    }
    found.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    found
        .into_iter()
        .map(|(_, _, path, entry)| (path, entry))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::{
        FileState, FileStates, PlannedAction, PlannerNames, Side, TextLoader, plan_paths,
    };

    /// Each version of a file is one line saying which it is.
    struct Versions<'a> {
        here: Option<&'a str>,
        new: Option<&'a str>,
    }

    impl TextLoader for Versions<'_> {
        fn text(&self, side: Side, _: &str) -> Option<String> {
            let version = match side {
                Side::Base => None,
                Side::Ours => self.here,
                Side::Theirs => self.new,
            };
            version.map(|v| format!("version {v}\n"))
        }
    }

    fn entry(version: &str) -> ManifestEntry {
        ManifestEntry {
            b: Vec::new(),
            sz: 0,
            h: version.into(),
            n: std::collections::BTreeSet::new(),
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn a_line_counts_as_often_as_it_stands() {
        let mut have = BTreeMap::new();
        assert!(take_in(&mut have, "- milk\n- eggs\n"));
        assert!(!take_in(&mut have, "- eggs\n- milk\n"));
        assert!(take_in(&mut have, "- milk\n- milk\n"), "the second one");
        assert!(!take_in(&mut have, "- milk\n- milk\n- eggs\n"));
    }

    /// Every way one file can stand at the last sync, here and in the new
    /// history, for a note and for a file that does not merge: with the base
    /// the rule leaves, no plan takes away or writes over what is here.
    #[test]
    fn a_copy_not_seen_takes_nothing_away_however_a_file_stands() {
        let names = PlannerNames {
            our_device: "Here",
            their_device: "There",
            date: "2026-12-23",
        };
        let versions = [None, Some("a"), Some("b")];
        for path in ["n.md", "p.bin"] {
            for last in versions {
                for here in [None, Some("a"), Some("b"), Some("c")] {
                    for new in versions {
                        let case = format!("{path}: last {last:?}, here {here:?}, new {new:?}");
                        let map = |version: Option<&str>| -> BTreeMap<String, ManifestEntry> {
                            version
                                .map(|v| (path.to_string(), entry(v)))
                                .into_iter()
                                .collect()
                        };
                        let states = |files: &BTreeMap<String, ManifestEntry>| -> FileStates {
                            files
                                .iter()
                                .filter(|(_, e)| !e.h.is_empty())
                                .map(|(path, e)| (path.clone(), FileState::new(e.h.clone())))
                                .collect()
                        };
                        let mut base = map(last);
                        drop_unseen_base(&mut base, Some(&map(new)));
                        let kept = base.values().any(|e| !e.h.is_empty());
                        assert_eq!(kept, last.is_some() && last == new, "{case}");
                        // Which note it was stays known.
                        assert_eq!(base.len(), usize::from(last.is_some()), "{case}");
                        let plans = plan_paths(
                            &states(&base),
                            &states(&map(here)),
                            &states(&map(new)),
                            &names,
                            &Versions { here, new },
                        )
                        .expect("planned");
                        let Some(here) = here else {
                            continue;
                        };
                        for plan in plans {
                            match plan.action {
                                PlannedAction::TakeTheirs => {
                                    assert_eq!(new, Some(here), "{case}");
                                }
                                PlannedAction::Merged(text) => {
                                    assert!(text.contains(&format!("version {here}")), "{case}");
                                }
                                PlannedAction::KeepOurs
                                | PlannedAction::ConflictCopy { .. }
                                | PlannedAction::SetAside { .. } => {}
                            }
                        }
                    }
                }
            }
        }
    }
}
