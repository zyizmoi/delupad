//! What a device does when the history a removal started had not seen its
//! copy: it puts back what it wrote itself (§7.2 "Your own words").

use std::collections::{BTreeMap, BTreeSet};

use delu_crypt::{BlobId, hex_decode};
use delu_ports::{PortError, RandomSource, Vault, VaultPath};

use super::{EngineError, HistoryHook, SyncEngine, sealed_key};
use crate::client::ClientError;
use crate::graph::{GraphManifest, MAX_WALKED, SeenWalk};
use crate::manifest::ManifestEntry;
use crate::strategy::{MergeStrategy, classify, conflict_copy_name, is_own_file};

/// The most names tried for one copy.
const COPY_NAMES: usize = 100;

/// The lines of `text` that say something.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
}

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
        graph: &BTreeMap<String, GraphManifest>,
    ) -> Result<Option<BTreeSet<String>>, EngineError> {
        let mut walk = SeenWalk::new(root, &named(synced));
        let mut fetched = Vec::new();
        while let Some((id, hash)) = walk.ask() {
            if let Some(node) = self.read_old(&id, hash, &mut fetched).await? {
                walk.read(hash, &node);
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
    /// a line that neither the note here, the new history's note nor an
    /// earlier copy does.
    async fn write_beside(
        &mut self,
        root: &GraphManifest,
        versions: Vec<(String, ManifestEntry)>,
    ) -> Result<bool, EngineError> {
        let mut held: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut wrote = false;
        for (path, entry) in versions {
            let Ok(note) = VaultPath::new(&path) else {
                continue;
            };
            let Some(version) = self.old_text(&path, &entry).await? else {
                continue;
            };
            if !held.contains_key(&path) {
                let mut have = BTreeSet::new();
                match self.vault.read(&note).await {
                    Ok(bytes) => {
                        have.extend(lines(&String::from_utf8_lossy(&bytes)).map(String::from));
                    }
                    Err(PortError::NotFound(_)) => {}
                    Err(error) => return Err(error.into()),
                }
                let new = root.snapshot.as_ref().and_then(|s| s.files.get(&path));
                if let Some(new) = new
                    && let Some(text) = self.old_text(&path, new).await?
                {
                    have.extend(lines(&text).map(String::from));
                }
                held.insert(path.clone(), have);
            }
            let have = held.entry(path.clone()).or_default();
            if lines(&version).all(|line| have.contains(line)) {
                continue;
            }
            have.extend(lines(&version).map(String::from));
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
