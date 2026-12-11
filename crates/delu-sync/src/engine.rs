//! The Delu Sync engine (§7.4, §7.6): one sync round is pull (fetch the
//! change feed, fold the manifest graph, three-way merge by the pure
//! planner, apply with hash-then-rename) then push (seal-and-upload local
//! changes under the seal-once journal, publish one delta or snapshot
//! manifest as the commit point).
//!
//! Pure logic over ports: local files through [`Vault`], durable engine
//! state through [`SyncStateStore`], HTTP through [`HttpClient`] (via the
//! slice-3 [`Client`] signed-call path), keys through `SecretStore` (via
//! the session), time through [`Clock`], randomness through
//! [`RandomSource`]. History snapshots are delegated to a
//! [`HistoryHook`] (the app wires it to `delu-doc` versions; tests record
//! calls) — this crate never replicates version naming or pruning.
//! Triggers, debounce and background flush are app glue (later slices).

use base64::Engine as _;
use std::collections::{BTreeMap, BTreeSet};

use delu_crypt::{BlobId, Kind, content_hash, device_fingerprint_text};
use delu_ports::{
    Clock, HttpClient, PortError, RandomSource, SecretStore, SyncStateStore, Vault, VaultPath,
};
use serde::{Deserialize, Serialize};

use crate::client::{Client, ClientConfig, ClientError, VaultSession};
use crate::graph::{FoldedGraph, GraphManifest, merge_head_entries, reachable_from, snapshot_at};
use crate::manifest::{DeltaManifest, ManifestError, RosterEntry, SnapshotManifest};
use crate::planner::{
    FileState, FileStates, PlannedAction, PlannedConflict, PlannerError, PlannerNames, plan_paths,
};

/// Why a sync round failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// A client ceremony/transport call failed.
    #[error(transparent)]
    Client(#[from] ClientError),
    /// A port call failed.
    #[error(transparent)]
    Port(#[from] PortError),
    /// A manifest would not decode.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// Envelope decryption or a cipher operation failed.
    #[error(transparent)]
    Crypto(#[from] delu_crypt::Error),
    /// The manifest graph is malformed or incomplete.
    #[error(transparent)]
    Graph(#[from] crate::graph::GraphError),
    /// Content planning failed (a JSONL log that will not union).
    #[error(transparent)]
    Planner(#[from] PlannerError),
    /// The pinned head is not reachable from the presented history: the
    /// server may have rolled back (§7.4). Nothing was applied.
    #[error("the server history no longer contains the pinned head; refusing to apply it")]
    Rollback,
    /// Fetched blob bytes do not hash to their manifest entry.
    #[error("blob content hash mismatch for {path}")]
    BlobHashMismatch {
        /// The path whose entry mismatched.
        path: String,
    },
    /// Stored engine state is malformed.
    #[error("sync state is malformed")]
    BadState,
}

/// Hooks the engine calls before overwriting or deleting a local file, so
/// the previous content can become a local version-history snapshot. The
/// app wires this to `delu-doc`'s versions store (the one owner of stamps
/// and pruning — "another device wrote it" forces a snapshot); tests use a
/// recording double.
pub trait HistoryHook {
    /// Called before `path`'s current content is replaced.
    fn before_overwrite(&mut self, path: &str, old_bytes: &[u8]);
    /// Called before `path` is deleted.
    fn before_remove(&mut self, path: &str, old_bytes: &[u8]);
}

/// A history hook that does nothing (tests and headless runs).
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHistory;

impl HistoryHook for NoopHistory {
    fn before_overwrite(&mut self, _path: &str, _old_bytes: &[u8]) {}
    fn before_remove(&mut self, _path: &str, _old_bytes: &[u8]) {}
}

/// Persisted per-vault engine state (`state/<vault>` in the state store).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncState {
    /// Change-feed cursor, stored verbatim (§7.4: opaque to clients).
    pub cursor: String,
    /// Pinned head manifest id (rollback detection, §7.4).
    pub head: Option<String>,
    /// Last-synced snapshot map (the merge base).
    pub snapshot: BTreeMap<String, crate::manifest::ManifestEntry>,
    /// Roster from the newest snapshot manifest folded.
    pub roster: Vec<RosterEntry>,
    /// Highest key epoch seen.
    pub epoch: u16,
    /// Deltas since the last snapshot (snapshot trigger, §7.4).
    pub since_snapshot: usize,
    /// Every manifest blob id ever folded (sealed store keys).
    pub manifest_ids: Vec<String>,
}

impl Default for SyncState {
    fn default() -> Self {
        Self {
            cursor: "0".into(),
            head: None,
            snapshot: BTreeMap::new(),
            roster: Vec::new(),
            epoch: 0,
            since_snapshot: 0,
            manifest_ids: Vec::new(),
        }
    }
}

/// One journalised upload (`journal/<vault>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalUpload {
    /// Path being uploaded.
    pub path: String,
    /// Hex SHA-256 of the plaintext.
    pub hash: String,
    /// Blob ids sealed for its chunks, in order.
    pub blob_ids: Vec<String>,
    /// Whether the server accepted every chunk.
    pub uploaded: bool,
}

/// The append-only (rewritten whole, it is small) upload journal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UploadJournal {
    /// Data uploads in flight or done-not-yet-committed.
    pub uploads: Vec<JournalUpload>,
    /// Sealed manifest blob id awaiting (re)send, when one is prepared.
    pub sealed_manifest: Option<String>,
}

/// One conflict the round produced, for the status line / merge view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRecord {
    /// The path.
    pub path: String,
    /// What happened.
    pub kind: PlannedConflict,
    /// Conflict-copy path written beside it, when one was.
    pub copy_path: Option<String>,
}

/// What one sync round did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RoundReport {
    /// Change-feed rows processed this round.
    pub pulled: usize,
    /// The manifest this round published, when it published.
    pub published: Option<BlobId>,
    /// Conflicts from the merge planner.
    pub conflicts: Vec<ConflictRecord>,
    /// Paths skipped because they changed while applying (left dirty).
    pub skipped_dirty: Vec<String>,
    /// An unknown envelope/manifest version stopped the push (§7.4).
    pub stopped_unknown_version: bool,
    /// Head after the round.
    pub head: Option<BlobId>,
}

/// The §1 synced set: everything except the never-synced rows. Paths are
/// vault-relative with `/` separators.
#[must_use]
pub fn is_synced(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.iter().any(|seg| seg.starts_with(".delu-tmp-")) {
        return false;
    }
    if path == ".git" || path.starts_with(".git/") {
        return false;
    }
    if path.starts_with(".assets/thumbs/") {
        return false;
    }
    if let Some(rest) = path.strip_prefix(".delu/library/") {
        if matches!(
            rest,
            "index.json" | "settings.json" | ".lock" | "index.json.bak"
        ) {
            return false;
        }
        if rest.starts_with("history/")
            || rest.starts_with("history-trash/")
            || rest.starts_with("moving/")
            || rest.starts_with("removed-assets/")
            || rest.starts_with("local/")
            || rest.starts_with("before-folders-")
            || rest.starts_with("migration.json")
        {
            return false;
        }
        if rest
            .rsplit('/')
            .next()
            .is_some_and(|name| name.contains(".corrupt-"))
        {
            return false;
        }
        if let Some(meta_rest) = rest.strip_prefix("meta/")
            && (meta_rest.contains(".tmp/") || rest.ends_with(".json.single"))
        {
            return false;
        }
        if rest.starts_with("trash/index.json") {
            return false;
        }
    }
    true
}

fn b64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn state_key(vault: delu_crypt::VaultId) -> String {
    format!("state/{vault}")
}

fn journal_key(vault: delu_crypt::VaultId) -> String {
    format!("journal/{vault}")
}

fn sealed_key(vault: delu_crypt::VaultId, blob: &str) -> String {
    format!("sealed/{vault}/{blob}")
}

fn base_key(vault: delu_crypt::VaultId, path: &str) -> String {
    format!("base/{vault}/{}", content_hash(path.as_bytes()))
}

/// The sync engine: one device's round trips against one vault.
pub struct SyncEngine<'a, V: Vault + Sync, R: RandomSource, H: HistoryHook> {
    http: &'a dyn HttpClient,
    secrets: &'a dyn SecretStore,
    vault: &'a V,
    state_store: &'a dyn SyncStateStore,
    clock: &'a dyn Clock,
    rng: &'a mut R,
    history: H,
    config: ClientConfig,
    session: VaultSession,
}

impl<'a, V: Vault + Sync, R: RandomSource, H: HistoryHook> SyncEngine<'a, V, R, H> {
    /// Builds an engine for an enrolled session.
    #[must_use]
    // Reason: every port and the session are required inputs; a builder would only hide them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: &'a dyn HttpClient,
        secrets: &'a dyn SecretStore,
        vault: &'a V,
        state_store: &'a dyn SyncStateStore,
        clock: &'a dyn Clock,
        rng: &'a mut R,
        history: H,
        config: ClientConfig,
        session: VaultSession,
    ) -> Self {
        Self {
            http,
            secrets,
            vault,
            state_store,
            clock,
            rng,
            history,
            config,
            session,
        }
    }

    /// The session this engine works for.
    #[must_use]
    pub fn session(&self) -> &VaultSession {
        &self.session
    }

    fn client(&mut self) -> Result<Client<'_, R>, EngineError> {
        Ok(Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?)
    }

    async fn load_state(&self) -> Result<SyncState, EngineError> {
        match self
            .state_store
            .get(&state_key(self.session.vault_id))
            .await?
        {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| EngineError::BadState),
            None => Ok(SyncState::default()),
        }
    }

    async fn save_state(&self, state: &SyncState) -> Result<(), EngineError> {
        let bytes = serde_json::to_vec(state).map_err(|_| EngineError::BadState)?;
        self.state_store
            .put(&state_key(self.session.vault_id), &bytes)
            .await?;
        Ok(())
    }

    async fn load_journal(&self) -> Result<UploadJournal, EngineError> {
        match self
            .state_store
            .get(&journal_key(self.session.vault_id))
            .await?
        {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| EngineError::BadState),
            None => Ok(UploadJournal::default()),
        }
    }

    async fn save_journal(&self, journal: &UploadJournal) -> Result<(), EngineError> {
        let bytes = serde_json::to_vec(journal).map_err(|_| EngineError::BadState)?;
        self.state_store
            .put(&journal_key(self.session.vault_id), &bytes)
            .await?;
        Ok(())
    }

    /// One signed GET; success body bytes, server refusals as `ClientError`.
    async fn signed_get(&mut self, path: &str) -> Result<Vec<u8>, EngineError> {
        let identity = self.session.identity.cloned();
        let response = self
            .client()?
            .call_for_engine("GET", path, b"", Some(&identity), false)
            .await?;
        Ok(response.body)
    }

    /// One signed PUT of envelope bytes.
    async fn signed_put(&mut self, path: &str, body: &[u8]) -> Result<(), EngineError> {
        let identity = self.session.identity.cloned();
        self.client()?
            .call_for_engine("PUT", path, body, Some(&identity), false)
            .await?;
        Ok(())
    }

    /// Fetches and decrypts one blob by id and expected kind.
    async fn fetch_blob_plain(
        &mut self,
        blob_id: BlobId,
        expected: Kind,
    ) -> Result<Vec<u8>, EngineError> {
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        let bytes = self.signed_get(&path).await?;
        let opened = delu_crypt::open(
            self.session.vault_key.as_bytes(),
            expected,
            self.session.vault_id,
            blob_id,
            &bytes,
        )?;
        Ok(opened.plaintext.to_vec())
    }

    /// Fetches a manifest entry's full plaintext, verifying its hash.
    async fn fetch_entry_text(
        &mut self,
        path: &str,
        entry: &crate::manifest::ManifestEntry,
    ) -> Result<Vec<u8>, EngineError> {
        let mut plain = Vec::with_capacity(usize::try_from(entry.sz).unwrap_or(0));
        for chunk in &entry.b {
            let blob_id: BlobId = chunk.parse().map_err(|_| EngineError::BadState)?;
            let part = self.fetch_blob_plain(blob_id, Kind::DataBlob).await?;
            plain.extend_from_slice(&part);
        }
        if content_hash(&plain).to_string() != entry.h {
            return Err(EngineError::BlobHashMismatch {
                path: path.to_string(),
            });
        }
        Ok(plain)
    }

    /// Local synced files as (path, bytes), sorted by path via `Vault::list`.
    async fn local_files(&self) -> Result<BTreeMap<String, Vec<u8>>, EngineError> {
        let mut out = BTreeMap::new();
        for path in self.vault.list("").await? {
            let text = path.as_str().to_string();
            if !is_synced(&text) {
                continue;
            }
            let bytes = self.vault.read(&path).await?;
            out.insert(text, bytes);
        }
        Ok(out)
    }

    async fn base_text(&self, path: &str) -> Result<Option<Vec<u8>>, EngineError> {
        Ok(self
            .state_store
            .get(&base_key(self.session.vault_id, path))
            .await?)
    }
}

impl<V: Vault + Sync, R: RandomSource, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// Decodes one sealed manifest envelope from the feed.
    fn decode_manifest(
        &self,
        blob_id: BlobId,
        kind_byte: u64,
        sealed: &[u8],
    ) -> Result<GraphManifest, EngineError> {
        let expected = if kind_byte == 3 {
            Kind::SnapshotManifest
        } else {
            Kind::Manifest
        };
        let opened = delu_crypt::open(
            self.session.vault_key.as_bytes(),
            expected,
            self.session.vault_id,
            blob_id,
            sealed,
        )?;
        let node = if kind_byte == 3 {
            GraphManifest::from_snapshot(SnapshotManifest::decode(&opened.plaintext)?)
        } else {
            GraphManifest::from_delta(DeltaManifest::decode(&opened.plaintext)?)
        };
        Ok(node)
    }

    /// Fetches one manifest blob's sealed bytes into the sealed store when
    /// absent, returning the bytes.
    async fn ensure_sealed(&mut self, blob_id: BlobId) -> Result<Vec<u8>, EngineError> {
        let key = sealed_key(self.session.vault_id, &blob_id.to_string());
        if let Some(bytes) = self.state_store.get(&key).await? {
            return Ok(bytes);
        }
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        let bytes = self.signed_get(&path).await?;
        self.state_store.put(&key, &bytes).await?;
        Ok(bytes)
    }

    /// Pulls the change feed from `cursor`, fetching new manifest blobs.
    /// Returns (graph, `last_good_cursor`, `stopped_unknown_version`, pulled).
    async fn pull_feed(
        &mut self,
        state: &mut SyncState,
        cursor: &str,
    ) -> Result<(BTreeMap<String, GraphManifest>, String, bool, usize), EngineError> {
        let mut graph: BTreeMap<String, GraphManifest> = BTreeMap::new();
        for id in state.manifest_ids.clone() {
            let key = sealed_key(self.session.vault_id, &id);
            if let Some(bytes) = self.state_store.get(&key).await? {
                let blob_id: BlobId = id.parse().map_err(|_| EngineError::BadState)?;
                let kind_byte = if matches!(delu_crypt::parse_header(&bytes), Ok(h) if h.kind_byte == 3)
                {
                    3
                } else {
                    2
                };
                if let Ok(node) = self.decode_manifest(blob_id, kind_byte, &bytes) {
                    graph.insert(id, node);
                }
            }
        }
        let mut good_cursor = cursor.to_string();
        let mut stopped = false;
        let mut pulled = 0usize;
        let mut next_cursor = cursor.to_string();
        'pages: loop {
            let path = format!(
                "/v1/vaults/{}/changes?since={next_cursor}&limit=500",
                self.session.vault_id
            );
            let body = self.signed_get(&path).await?;
            let page: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| EngineError::BadState)?;
            let changes = page["changes"].as_array().ok_or(EngineError::BadState)?;
            for change in changes {
                pulled += 1;
                let seq = change["seq"].as_u64().ok_or(EngineError::BadState)?;
                let kind_byte = change["kind"].as_u64().unwrap_or(0);
                let blob_text = change["blob_id"]
                    .as_str()
                    .ok_or(EngineError::BadState)?
                    .to_string();
                if kind_byte == 2 || kind_byte == 3 {
                    let blob_id: BlobId = blob_text.parse().map_err(|_| EngineError::BadState)?;
                    if !graph.contains_key(&blob_text) {
                        let sealed = self.ensure_sealed(blob_id).await?;
                        match self.decode_manifest(blob_id, kind_byte, &sealed) {
                            Ok(node) => {
                                graph.insert(blob_text.clone(), node);
                                if !state.manifest_ids.contains(&blob_text) {
                                    state.manifest_ids.push(blob_text.clone());
                                }
                            }
                            Err(
                                EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))
                                | EngineError::Manifest(ManifestError::UnknownVersion(_)),
                            ) => {
                                stopped = true;
                                break 'pages;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                } else if kind_byte != 1 {
                    // A kind this build does not know (§7.3): stop pushing,
                    // keep the cursor behind it.
                    stopped = true;
                    break 'pages;
                }
                good_cursor = seq.to_string();
            }
            next_cursor = page["next_cursor"]
                .as_str()
                .ok_or(EngineError::BadState)?
                .to_string();
            if page["has_more"].as_bool() != Some(true) {
                break;
            }
        }
        Ok((graph, good_cursor, stopped, pulled))
    }

    /// Merges divergent heads at entry level, resolving content conflicts
    /// through the planner. Returns (merged files, merged texts for
    /// placeholders, conflicts found).
    async fn resolve_remote(
        &mut self,
        graph: &BTreeMap<String, GraphManifest>,
        folded: &FoldedGraph,
    ) -> Result<ResolvedRemote, EngineError> {
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        let mut conflicts: Vec<ConflictRecord> = Vec::new();
        if folded.heads.len() <= 1 {
            return Ok(ResolvedRemote {
                files: folded.files.clone(),
                roster: folded.roster.clone(),
                texts,
                conflicts,
            });
        }
        // Common ancestor of all heads: deepest (max at, then id) shared ancestor.
        let mut common: Option<BTreeSet<String>> = None;
        for head in &folded.heads {
            let reach = reachable_from(graph, std::slice::from_ref(head));
            common = Some(match common {
                None => reach,
                Some(prev) => prev.intersection(&reach).cloned().collect(),
            });
        }
        let ancestor = common
            .unwrap_or_default()
            .into_iter()
            .max_by_key(|id| (graph.get(id).map_or(0, |n| n.at), id.clone()));
        let base_files = match &ancestor {
            Some(id) => snapshot_at(graph, id)?,
            None => BTreeMap::new(),
        };
        let mut acc = snapshot_at(graph, &folded.heads[0])?;
        for head in &folded.heads[1..] {
            let head_files = snapshot_at(graph, head)?;
            let merged = merge_head_entries(&base_files, &acc, &head_files);
            acc = merged.files.clone();
            for path in &merged.conflicts {
                let their_device = graph
                    .get(head)
                    .and_then(|node| {
                        node.snapshot
                            .as_ref()
                            .map(|s| s.device_name.clone())
                            .or_else(|| node.delta.as_ref().map(|d| d.device_name.clone()))
                    })
                    .unwrap_or_default();
                self.resolve_entry_conflict(
                    &base_files,
                    &head_files,
                    path,
                    &their_device,
                    &mut acc,
                    &mut texts,
                    &mut conflicts,
                )
                .await?;
            }
        }
        Ok(ResolvedRemote {
            files: acc,
            roster: folded.roster.clone(),
            texts,
            conflicts,
        })
    }

    /// Content-resolves one entry-level head conflict in `acc` via the planner.
    #[allow(clippy::too_many_arguments)]
    async fn resolve_entry_conflict(
        &mut self,
        base_files: &BTreeMap<String, crate::manifest::ManifestEntry>,
        head_files: &BTreeMap<String, crate::manifest::ManifestEntry>,
        path: &str,
        their_device: &str,
        acc: &mut BTreeMap<String, crate::manifest::ManifestEntry>,
        texts: &mut BTreeMap<String, String>,
        conflicts: &mut Vec<ConflictRecord>,
    ) -> Result<(), EngineError> {
        let base_entry = base_files.get(path).cloned();
        let ours_entry = acc.get(path).cloned();
        let theirs_entry = head_files.get(path).cloned();
        let state = |entry: &Option<crate::manifest::ManifestEntry>,
                     text: Option<String>|
         -> FileStates {
            match entry {
                Some(e) => BTreeMap::from([(path.to_string(), FileState::new(e.h.clone(), text))]),
                None => BTreeMap::new(),
            }
        };
        let base_text = match &base_entry {
            Some(e) => String::from_utf8(self.fetch_entry_text(path, e).await?).ok(),
            None => None,
        };
        let ours_text = match &ours_entry {
            Some(e) => String::from_utf8(self.fetch_entry_text(path, e).await?).ok(),
            None => None,
        };
        let theirs_text = match &theirs_entry {
            Some(e) => String::from_utf8(self.fetch_entry_text(path, e).await?).ok(),
            None => None,
        };
        let plans = plan_paths(
            &state(&base_entry, base_text),
            &state(&ours_entry, ours_text),
            &state(&theirs_entry, theirs_text),
            &PlannerNames {
                their_device,
                date: &self.today(),
            },
        )?;
        for plan in plans {
            let copy_path = match &plan.action {
                PlannedAction::ConflictCopy { copy_path, .. } => Some(copy_path.clone()),
                _ => None,
            };
            if let Some(kind) = plan.conflict {
                conflicts.push(ConflictRecord {
                    path: path.to_string(),
                    kind,
                    copy_path,
                });
            }
            match plan.action {
                PlannedAction::TakeTheirs => match &theirs_entry {
                    Some(entry) => {
                        acc.insert(path.to_string(), entry.clone());
                    }
                    None => {
                        acc.remove(path);
                    }
                },
                PlannedAction::Merged(text) => {
                    acc.insert(path.to_string(), placeholder_entry(&text));
                    texts.insert(path.to_string(), text);
                }
                PlannedAction::ConflictCopy {
                    merged_text: Some(text),
                    copy_path,
                } => {
                    acc.insert(path.to_string(), placeholder_entry(&text));
                    texts.insert(path.to_string(), text);
                    if let Some(entry) = &theirs_entry {
                        acc.insert(copy_path, entry.clone());
                    }
                }
                PlannedAction::ConflictCopy {
                    merged_text: None,
                    copy_path,
                } => {
                    if let Some(entry) = &theirs_entry {
                        acc.insert(copy_path, entry.clone());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The remote snapshot after head merging.
struct ResolvedRemote {
    files: BTreeMap<String, crate::manifest::ManifestEntry>,
    roster: Vec<RosterEntry>,
    texts: BTreeMap<String, String>,
    conflicts: Vec<ConflictRecord>,
}

fn placeholder_entry(text: &str) -> crate::manifest::ManifestEntry {
    crate::manifest::ManifestEntry {
        b: Vec::new(),
        sz: u64::try_from(text.len()).unwrap_or(u64::MAX),
        h: content_hash(text.as_bytes()).to_string(),
        extra: serde_json::Map::new(),
    }
}

/// `YYYY-MM-DD` for a Unix-ms timestamp (civil-from-days, no clock reads).
fn today_from_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

impl<V: Vault + Sync, R: RandomSource, H: HistoryHook> SyncEngine<'_, V, R, H> {
    fn today(&self) -> String {
        today_from_ms(self.clock.now_ms())
    }

    /// One conditional local write; false when the file changed since plan.
    async fn write_path(
        &mut self,
        path: &str,
        new_bytes: &[u8],
        expected_hash: &str,
        old_bytes: Option<&[u8]>,
    ) -> Result<bool, EngineError> {
        if let Some(old) = old_bytes {
            self.history.before_overwrite(path, old);
        }
        let vault_path = VaultPath::new(path).map_err(|_| EngineError::BadState)?;
        match self
            .vault
            .write_if_unchanged(&vault_path, expected_hash, new_bytes)
            .await
        {
            Ok(()) => Ok(true),
            Err(PortError::Changed(_)) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// One sync round: pull, merge, apply, then upload and publish unless
    /// an unknown version stopped the push. See the module docs.
    // Reason: one round is one sequence; splitting it would scatter the
    // pull/apply/publish ordering the seal-once journal depends on.
    #[allow(clippy::too_many_lines)]
    ///
    /// # Errors
    /// [`EngineError`] on transport, graph, manifest, crypto or planner
    /// failure, or [`EngineError::Rollback`] when the pinned head is gone.
    pub async fn sync_round(&mut self) -> Result<RoundReport, EngineError> {
        let mut report = RoundReport::default();
        let mut state = self.load_state().await?;
        let old_snapshot = state.snapshot.clone();
        let mut journal = self.load_journal().await?;
        let cursor0 = state.cursor.clone();
        let (graph, last_good_cursor, stopped, pulled) =
            self.pull_feed(&mut state, &cursor0).await?;
        report.pulled = pulled;
        report.stopped_unknown_version = stopped;
        let folded = crate::graph::fold(&graph)?;
        if let Some(pin) = &state.head
            && !reachable_from(&graph, &folded.heads).contains(pin)
        {
            return Err(EngineError::Rollback);
        }
        let remote = self.resolve_remote(&graph, &folded).await?;
        report.conflicts.extend(remote.conflicts.iter().cloned());
        let local = self.local_files().await?;
        // Planner inputs. Texts are fetched only where the rules read them:
        // paths both sides changed (by hash) against the base.
        let mut base_states: FileStates = BTreeMap::new();
        let mut ours_states: FileStates = BTreeMap::new();
        let mut theirs_states: FileStates = BTreeMap::new();
        for (path, bytes) in &local {
            ours_states.insert(
                path.clone(),
                FileState::new(
                    content_hash(bytes).to_string(),
                    String::from_utf8(bytes.clone()).ok(),
                ),
            );
        }
        for (path, entry) in &state.snapshot {
            base_states.insert(path.clone(), FileState::new(entry.h.clone(), None));
        }
        for (path, entry) in &remote.files {
            let text = remote.texts.get(path).cloned();
            theirs_states.insert(path.clone(), FileState::new(entry.h.clone(), text));
        }
        let all_paths: BTreeSet<String> = base_states
            .keys()
            .chain(ours_states.keys())
            .chain(theirs_states.keys())
            .cloned()
            .collect();
        for path in &all_paths {
            let (pb, po, pt) = (
                base_states.get(path),
                ours_states.get(path),
                theirs_states.get(path),
            );
            let ours_hash = po.map(|s| s.hash.as_str());
            let theirs_hash = pt.map(|s| s.hash.as_str());
            let base_hash = pb.map(|s| s.hash.as_str());
            if ours_hash == theirs_hash || theirs_hash == base_hash || ours_hash == base_hash {
                continue;
            }
            // Both changed differently: the planner needs texts.
            if state.snapshot.contains_key(path) {
                let base_text = match self.base_text(path).await? {
                    Some(bytes) => String::from_utf8(bytes).ok(),
                    None => None,
                };
                if let Some(state_entry) = base_states.get_mut(path) {
                    state_entry.text = base_text;
                }
            }
            if base_states.get(path).is_some_and(|s| s.text.is_none())
                && state.snapshot.contains_key(path)
                && crate::strategy::classify(path) == crate::strategy::MergeStrategy::Markdown3Way
            {
                // No stored base text for a markdown file both sides
                // changed: never merge against an invented empty base;
                // dropping theirs' text forces keep-both (§7.4 lost base).
                if let Some(state_entry) = theirs_states.get_mut(path) {
                    state_entry.text = None;
                }
            }
            if theirs_states.get(path).is_some_and(|s| s.text.is_none())
                && let Some(entry) = remote.files.get(path)
                && !entry.b.is_empty()
            {
                let bytes = self.fetch_entry_text(path, entry).await?;
                if let Some(state_entry) = theirs_states.get_mut(path) {
                    state_entry.text = String::from_utf8(bytes).ok();
                }
            }
        }
        // The copy-name device is the remote writer's; the merged remote
        // snapshot does not carry per-path writers, so use the head
        // manifest's writer name when one head is known.
        let their_device = folded
            .heads
            .first()
            .and_then(|head| graph.get(head))
            .and_then(|node| {
                node.snapshot
                    .as_ref()
                    .map(|s| s.device_name.clone())
                    .or_else(|| node.delta.as_ref().map(|d| d.device_name.clone()))
            })
            .unwrap_or_else(|| self.config.device_name.clone());
        let today = self.today();
        let names = PlannerNames {
            their_device: &their_device,
            date: &today,
        };
        let plans = plan_paths(&base_states, &ours_states, &theirs_states, &names)?;
        for plan in &plans {
            self.apply_plan(plan, &local, &remote, &mut report.skipped_dirty)
                .await?;
            if let Some(kind) = plan.conflict {
                let copy_path = match &plan.action {
                    PlannedAction::ConflictCopy { copy_path, .. } => Some(copy_path.clone()),
                    _ => None,
                };
                if !report
                    .conflicts
                    .iter()
                    .any(|c| c.path == plan.path && c.kind == kind)
                {
                    report.conflicts.push(ConflictRecord {
                        path: plan.path.clone(),
                        kind,
                        copy_path,
                    });
                }
            }
            if let PlannedAction::ConflictCopy { .. } = plan.action {
                // (conflict recorded above)
            }
        }
        // Skipped-dirty detection lives in apply_plan via the report fill
        // below: plans whose write lost the hash race are rechecked here.
        let post_local = self.local_files().await?;
        let mut new_snapshot = remote.files.clone();
        let mut published_roster = remote.roster.clone();
        let mut published_since = folded.since_snapshot;
        if stopped {
            state.cursor = last_good_cursor;
            state.snapshot = new_snapshot;
            state.roster = remote.roster.clone();
            state.epoch = state.epoch.max(folded.epoch);
            state.since_snapshot = folded.since_snapshot;
            if folded.heads.len() == 1 {
                state.head = folded.heads.first().cloned();
            }
            self.save_state(&state).await?;
            self.save_base_texts(&post_local, &old_snapshot).await?;
            report.head = state.head.as_ref().and_then(|h| h.parse().ok());
            return Ok(report);
        }
        // Upload local changes against the merged remote snapshot.
        let mut changed: BTreeMap<String, crate::manifest::ManifestEntry> = BTreeMap::new();
        for (path, bytes) in &post_local {
            let hash = content_hash(bytes).to_string();
            if let Some(remote_entry) = remote.files.get(path)
                && remote_entry.h == hash
                && !remote_entry.b.is_empty()
            {
                continue;
            }
            let entry = self.upload_file(path, bytes, &mut journal).await?;
            new_snapshot.insert(path.clone(), entry.clone());
            changed.insert(path.clone(), entry);
        }
        let deleted: Vec<String> = remote
            .files
            .keys()
            .filter(|p| !post_local.contains_key(*p))
            .cloned()
            .collect();
        for path in &deleted {
            new_snapshot.remove(path);
        }
        if !changed.is_empty() || !deleted.is_empty() || journal.sealed_manifest.is_some() {
            let (published, roster, since) = self
                .publish_manifest(
                    &mut journal,
                    &folded,
                    &remote,
                    &new_snapshot,
                    &changed,
                    &deleted,
                )
                .await?;
            report.published = Some(published);
            published_roster = roster;
            published_since = since;
            state.head = Some(published.to_string());
        } else if folded.heads.len() == 1 {
            state.head = folded.heads.first().cloned();
        }
        state.cursor = last_good_cursor;
        state.snapshot = new_snapshot;
        state.roster = published_roster;
        state.epoch = state.epoch.max(folded.epoch).max(self.session.epoch);
        state.since_snapshot = published_since;
        self.save_state(&state).await?;
        self.save_base_texts(&post_local, &old_snapshot).await?;
        report.head = state.head.as_ref().and_then(|h| h.parse().ok());
        Ok(report)
    }

    async fn save_base_texts(
        &self,
        post_local: &BTreeMap<String, Vec<u8>>,
        old_snapshot: &BTreeMap<String, crate::manifest::ManifestEntry>,
    ) -> Result<(), EngineError> {
        for (path, bytes) in post_local {
            let hash = content_hash(bytes).to_string();
            let unchanged = old_snapshot.get(path).is_some_and(|e| e.h == hash);
            if !unchanged {
                self.state_store
                    .put(&base_key(self.session.vault_id, path), bytes)
                    .await?;
            }
        }
        for path in old_snapshot.keys() {
            if !post_local.contains_key(path) {
                self.state_store
                    .delete(&base_key(self.session.vault_id, path))
                    .await?;
            }
        }
        Ok(())
    }
}

impl<V: Vault + Sync, R: RandomSource, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// Bytes for a remote entry: merged text when the head merge produced
    /// one, otherwise its blobs fetched and hash-verified.
    async fn remote_bytes(
        &mut self,
        path: &str,
        entry: &crate::manifest::ManifestEntry,
        remote: &ResolvedRemote,
    ) -> Result<Vec<u8>, EngineError> {
        if let Some(text) = remote.texts.get(path) {
            return Ok(text.as_bytes().to_vec());
        }
        self.fetch_entry_text(path, entry).await
    }

    /// Applies one planner decision to local files.
    #[allow(clippy::too_many_arguments)]
    async fn apply_plan(
        &mut self,
        plan: &crate::planner::PathPlan,
        local: &BTreeMap<String, Vec<u8>>,
        remote: &ResolvedRemote,
        skipped_dirty: &mut Vec<String>,
    ) -> Result<(), EngineError> {
        let path = plan.path.as_str();
        let old = local.get(path);
        let expected = old.map_or_else(String::new, |b| content_hash(b).to_string());
        match &plan.action {
            PlannedAction::KeepOurs => Ok(()),
            PlannedAction::TakeTheirs => {
                if let Some(entry) = remote.files.get(path) {
                    let bytes = self.remote_bytes(path, entry, remote).await?;
                    if !self
                        .write_path(path, &bytes, &expected, old.map(Vec::as_slice))
                        .await?
                    {
                        skipped_dirty.push(path.to_string());
                    }
                } else if let Some(old_bytes) = old {
                    // Theirs deleted it; remove ours only if unchanged since plan.
                    let vault_path = VaultPath::new(path).map_err(|_| EngineError::BadState)?;
                    match self.vault.read(&vault_path).await {
                        Ok(current) if content_hash(&current).to_string() == expected => {
                            self.history.before_remove(path, old_bytes);
                            self.vault.remove(&vault_path).await?;
                        }
                        Ok(_) => skipped_dirty.push(path.to_string()),
                        Err(PortError::NotFound(_)) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                Ok(())
            }
            PlannedAction::Merged(text) => {
                if !self
                    .write_path(path, text.as_bytes(), &expected, old.map(Vec::as_slice))
                    .await?
                {
                    skipped_dirty.push(path.to_string());
                }
                Ok(())
            }
            PlannedAction::ConflictCopy {
                merged_text,
                copy_path,
            } => {
                // Preserve theirs at the copy path first, then ours/merged at path.
                if let Some(entry) = remote.files.get(path) {
                    let copy_bytes = self.remote_bytes(path, entry, remote).await?;
                    if !self.write_path(copy_path, &copy_bytes, "", None).await? {
                        skipped_dirty.push(copy_path.clone());
                        return Ok(());
                    }
                }
                if let Some(text) = merged_text
                    && !self
                        .write_path(path, text.as_bytes(), &expected, old.map(Vec::as_slice))
                        .await?
                {
                    skipped_dirty.push(path.to_string());
                }
                Ok(())
            }
        }
    }

    /// Seals and uploads every chunk of one file (journal-first, seal-once;
    /// a 409 on a data blob picks a new blob id and reseals).
    async fn upload_file(
        &mut self,
        path: &str,
        bytes: &[u8],
        journal: &mut UploadJournal,
    ) -> Result<crate::manifest::ManifestEntry, EngineError> {
        let hash = content_hash(bytes).to_string();
        let chunks: Vec<&[u8]> = if bytes.is_empty() {
            vec![&[][..]]
        } else {
            bytes.chunks(1024 * 1024).collect()
        };
        let mut entry = match journal
            .uploads
            .iter()
            .find(|u| u.path == path && u.hash == hash)
        {
            Some(found) if found.blob_ids.len() == chunks.len() => found.clone(),
            _ => {
                let mut blob_ids = Vec::with_capacity(chunks.len());
                for _ in &chunks {
                    blob_ids.push(BlobId::generate(self.rng)?.to_string());
                }
                JournalUpload {
                    path: path.to_string(),
                    hash: hash.clone(),
                    blob_ids,
                    uploaded: false,
                }
            }
        };
        if !entry.uploaded {
            for (index, chunk) in chunks.iter().enumerate() {
                let mut blob_id: BlobId = entry.blob_ids[index]
                    .parse()
                    .map_err(|_| EngineError::BadState)?;
                let mut attempts = 0;
                loop {
                    attempts += 1;
                    let sealed = delu_crypt::seal(
                        self.rng,
                        self.session.vault_key.as_bytes(),
                        Kind::DataBlob,
                        self.session.epoch,
                        self.session.vault_id,
                        blob_id,
                        chunk,
                    )?;
                    let put_path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
                    match self.signed_put(&put_path, &sealed).await {
                        Ok(()) => break,
                        Err(EngineError::Client(ClientError::Rejected { status: 409, .. }))
                            if attempts < 3 =>
                        {
                            blob_id = BlobId::generate(self.rng)?;
                            entry.blob_ids[index] = blob_id.to_string();
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
            entry.uploaded = true;
        }
        match journal
            .uploads
            .iter_mut()
            .find(|u| u.path == path && u.hash == hash)
        {
            Some(existing) => *existing = entry.clone(),
            None => journal.uploads.push(entry.clone()),
        }
        self.save_journal(journal).await?;
        Ok(crate::manifest::ManifestEntry {
            b: entry.blob_ids,
            sz: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            h: hash,
            extra: serde_json::Map::new(),
        })
    }

    /// Publishes the round's manifest (delta against every folded head, or
    /// a snapshot past the §7.4 triggers), reusing journal-sealed bytes on
    /// retry. Returns (blob id, roster, `since_snapshot` after publish).
    #[allow(clippy::too_many_arguments)]
    async fn publish_manifest(
        &mut self,
        journal: &mut UploadJournal,
        folded: &FoldedGraph,
        remote: &ResolvedRemote,
        new_snapshot: &BTreeMap<String, crate::manifest::ManifestEntry>,
        changed: &BTreeMap<String, crate::manifest::ManifestEntry>,
        deleted: &[String],
    ) -> Result<(BlobId, Vec<RosterEntry>, usize), EngineError> {
        if let Some(existing) = journal.sealed_manifest.clone() {
            let key = sealed_key(self.session.vault_id, &existing);
            if let Some(bytes) = self.state_store.get(&key).await? {
                let blob_id: BlobId = existing.parse().map_err(|_| EngineError::BadState)?;
                let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
                self.signed_put(&path, &bytes).await?;
                let (roster, since) = self.roster_and_since(&bytes, blob_id, folded, remote)?;
                *journal = UploadJournal::default();
                self.save_journal(journal).await?;
                return Ok((blob_id, roster, since));
            }
        }
        let blob_id = BlobId::generate(self.rng)?;
        let fingerprint = device_fingerprint_text(&self.session.identity.ed_pub());
        let snapshot_needed = folded.since_snapshot >= 100;
        let (sealed, roster, since) = if snapshot_needed {
            let mut roster = remote.roster.clone();
            let own = RosterEntry {
                fingerprint: fingerprint.clone(),
                ed_pub: b64_encode(&self.session.identity.ed_pub()),
                x25519_pub: b64_encode(&self.session.identity.x_pub()),
                name: self.config.device_name.clone(),
                scope: "admin".into(),
                extra: serde_json::Map::new(),
            };
            match roster.iter_mut().find(|r| r.fingerprint == fingerprint) {
                Some(existing) => *existing = own,
                None => roster.push(own),
            }
            let snapshot = SnapshotManifest {
                v: crate::manifest::MANIFEST_VERSION,
                key_epoch: self.session.epoch,
                at: self.clock.now_ms(),
                device: fingerprint,
                device_name: self.config.device_name.clone(),
                files: new_snapshot.clone(),
                roster: roster.clone(),
                extra: folded.extra.clone(),
            };
            let encoded = snapshot.encode();
            if encoded.len() > 16 * 1024 * 1024 {
                return Err(EngineError::BadState);
            }
            let sealed = delu_crypt::seal(
                self.rng,
                self.session.vault_key.as_bytes(),
                Kind::SnapshotManifest,
                self.session.epoch,
                self.session.vault_id,
                blob_id,
                &encoded,
            )?;
            (sealed, roster, 0)
        } else {
            let delta = DeltaManifest {
                v: crate::manifest::MANIFEST_VERSION,
                parents: folded.heads.clone(),
                key_epoch: self.session.epoch,
                at: self.clock.now_ms(),
                device: fingerprint,
                device_name: self.config.device_name.clone(),
                upserts: changed.clone(),
                deletes: deleted.to_vec(),
                extra: folded.extra.clone(),
            };
            let sealed = delu_crypt::seal(
                self.rng,
                self.session.vault_key.as_bytes(),
                Kind::Manifest,
                self.session.epoch,
                self.session.vault_id,
                blob_id,
                &delta.encode(),
            )?;
            (sealed, remote.roster.clone(), folded.since_snapshot + 1)
        };
        let key = sealed_key(self.session.vault_id, &blob_id.to_string());
        self.state_store.put(&key, &sealed).await?;
        journal.sealed_manifest = Some(blob_id.to_string());
        self.save_journal(journal).await?;
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        self.signed_put(&path, &sealed).await?;
        *journal = UploadJournal::default();
        self.save_journal(journal).await?;
        Ok((blob_id, roster, since))
    }

    fn roster_and_since(
        &self,
        sealed: &[u8],
        blob_id: BlobId,
        folded: &FoldedGraph,
        remote: &ResolvedRemote,
    ) -> Result<(Vec<RosterEntry>, usize), EngineError> {
        let header = delu_crypt::parse_header(sealed)?;
        let node = self.decode_manifest(blob_id, u64::from(header.kind_byte), sealed)?;
        Ok(match node.snapshot {
            Some(snapshot) => (snapshot.roster, 0),
            None => (remote.roster.clone(), folded.since_snapshot + 1),
        })
    }
}
