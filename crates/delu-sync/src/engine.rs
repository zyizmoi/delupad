//! The Delu Sync engine (§7.4, §7.6, round-transaction revision): one sync
//! round is resend-pending, pull (fetch feed, fold graph, resolve heads,
//! plan, apply), a pull commit, then push (journaled uploads, one delta
//! or snapshot manifest as the commit point) and a push commit. A failed
//! or stopped push never records unpushed state as synced or as a merge
//! base, and a retry never resends a stale manifest or doubles a
//! conflict copy.
//!
//! Pure logic over ports: local files through [`Vault`], durable engine
//! state through [`SyncStateStore`], HTTP through [`HttpClient`] (via the
//! slice-3 [`Client`] signed-call path), keys through `SecretStore` (via
//! the session), time through [`Clock`], randomness through
//! [`RandomSource`]. History snapshots are delegated to a
//! [`HistoryHook`] that returns `Result`: the engine reads and
//! hash-checks the current bytes at apply time, calls the hook with
//! exactly those bytes, and only then runs the conditional write —
//! a refused hook or failed check leaves the file untouched (§7.6).
//! Triggers, debounce and background flush are app glue (later
//! slices).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use delu_annot::is_synced;
use delu_crypt::{
    BlobId, HistoryRoot, Kind, OpenedEnvelope, Recipient, VaultKey, content_hash,
    device_fingerprint, device_fingerprint_text, hex_encode, parse_header, sign_change,
    split_change, verify_change,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, Meta, PortError, RandomSource, SecretStore, SyncStateStore,
    Vault, VaultPath,
};
use serde::{Deserialize, Serialize};

use crate::client::{
    Client, ClientConfig, ClientError, RemovedDevice, VaultSession, b64_decode, blobs_reply,
    own_roster_entry,
};
use crate::graph::{
    FoldedGraph, GraphManifest, changed_names, drop_unfoldable, fold, merge_head_entries,
    reachable_from, snapshot_at, versions_since,
};
use crate::manifest::{
    DeltaManifest, LeftOut, ManifestEntry, ManifestError, NoteId, RosterEntry, SnapshotManifest,
};
use crate::names;
use crate::planner::{
    FileState, FileStates, PlannedAction, PlannedConflict, PlannerError, PlannerNames, Side,
    TextLoader, plan_paths, plan_some_paths, planner_text,
};
use crate::resolve::CLASH_OPEN;
use crate::rotation::{Follow, Keys, entry_fingerprint, signed_its_wrap_key};
use crate::strategy::is_own_file;

mod own_words;

/// The server's code for a blob or approval sealed under a replaced key.
const STALE_EPOCH: &str = "stale_epoch";
/// The server's codes for a removal made from a view that is no longer its own.
const MOVED: [&str; 2] = [STALE_EPOCH, "changes_arrived"];
fn is_moved(error: &EngineError) -> bool {
    matches!(error, EngineError::Client(ClientError::Rejected { code, .. }) if MOVED.contains(&code.as_str()))
}

/// What a server with no room left answers to a new file.
const STORAGE_FULL: &str = "storage_full";

/// Who asked for a removal, which says what it may stop on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Removal {
    /// The person. A round joins changes sent at once before the root is made.
    Asked,
    /// The person, on a server with no room for what that round would send.
    AskedNoRoom,
    /// Merge and sync.
    Merge,
}

fn is_no_room(error: &EngineError) -> bool {
    matches!(error, EngineError::Client(ClientError::Rejected { code, .. }) if code == STORAGE_FULL)
}

fn is_stale_epoch(error: &EngineError) -> bool {
    matches!(error, EngineError::Client(ClientError::Rejected { code, .. }) if code == STALE_EPOCH)
}

fn keys_error(error: ClientError) -> EngineError {
    match error {
        ClientError::Rollback => EngineError::Rollback,
        other => other.into(),
    }
}

/// Whether `listed` still gives this device a name it no longer has.
fn renamed(identity: &crate::client::DeviceIdentity, listed: &[RosterEntry], name: &str) -> bool {
    let own = device_fingerprint_text(&identity.ed_pub());
    listed
        .iter()
        .any(|entry| entry.fingerprint == own && entry.name != name)
}

/// Whether two device lists name the same devices with the same keys. Names
/// may differ: a device renames only itself ([`renamed`]). A changed key is put
/// right by publishing the list again.
fn same_devices(a: &[RosterEntry], b: &[RosterEntry]) -> bool {
    a.len() == b.len()
        && a.iter().all(|x| {
            b.iter().any(|y| {
                y.fingerprint == x.fingerprint
                    && y.ed_pub == x.ed_pub
                    && y.x25519_pub == x.x25519_pub
                    && y.wrap_sig == x.wrap_sig
            })
        })
}

/// The fewest deletes that pause a round for being most of the library
/// (more than half of the synced files). Deleting every synced file
/// pauses whatever the count.
const MOST_DELETES_FLOOR: usize = 3;

/// How a joining device's notes stand against the synced copy, counted before
/// its first round ([`SyncEngine::join_preview`]). Every note on either side is
/// in exactly one of the four.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct JoinPreview {
    /// Notes with the same text on both sides.
    pub same: usize,
    /// Notes on both sides whose text differs, whichever side changed it.
    pub differ: usize,
    /// Notes in this folder and not in the synced copy.
    pub only_here: usize,
    /// Notes in the synced copy and not in this folder.
    pub only_there: usize,
    /// Devices signed out by the key change a Recover owed, which this count
    /// made first.
    pub signed_out: usize,
}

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
    /// The server's history is older than, or different from, what this
    /// device last saw: it was restored from a backup, or it rolled back
    /// on purpose, and the two look the same (§7.6). Nothing was applied
    /// or sent. Only [`SyncEngine::merge_with_server`], on the person's
    /// word, carries on from that server.
    #[error("the server history is older than what this device last saw")]
    Rollback,
    /// This device is in no device list yet, so the others could not check a
    /// removal it made: a round has to finish first.
    #[error("sync once before removing a device")]
    NotListed,
    /// This device was handed its copy of the recovery public key by another,
    /// and the server holds a different one. Nothing was removed: a new key
    /// wrapped to the wrong copy could be opened by whoever made it.
    #[error(
        "Not removed: this device and your sync server disagree about your recovery key. Remove it from the device where you set up sync, or press Turn off here, then Recover\u{2026} with your recovery key. Check {added_by} too: it added this device."
    )]
    RecoveryKeyDiffers {
        /// The device that handed over this device's copy, by name.
        added_by: String,
    },
    /// The server sent a change that no signature holds for: it does not say
    /// which device made it (§7.2). Nothing was applied or sent.
    /// A device that stays sent a change from a newer version, so the copy a
    /// removal starts from would be missing it. Nothing was removed.
    #[error("Update Delupad, then remove the device.")]
    UpdateNeeded,
    /// The first change of a new history is not the one the removal named, or
    /// not signed by the device that made it (§7.2). Nothing was applied or
    /// sent.
    #[error(
        "Syncing stopped: your server sent a copy of your library that your devices did not make. Your notes are unchanged. Check the server address, or ask whoever runs the server."
    )]
    RootRefused,
    /// The server does not hold a file's content, or holds bytes that do not
    /// open. That path alone is left as it is (§7.2 "What cannot be read").
    #[error("the content of {path} is missing on the server")]
    MissingContent {
        /// The path whose content is missing.
        path: String,
    },
    /// Fetched blob bytes do not hash to their manifest entry.
    #[error("blob content hash mismatch for {path}")]
    BlobHashMismatch {
        /// The path whose entry mismatched.
        path: String,
    },
    /// Stored engine state is malformed.
    #[error("sync state is malformed")]
    BadState,
    /// The mass-delete guard refused the round before anything was
    /// applied or sent: it would delete every synced file, or most of
    /// them, on the other devices, as a wiped or unmounted library
    /// would. Confirm the delete (or put the files back), allow it with
    /// `set_allow_mass_delete(true)`, and round again.
    #[error("refusing to delete {deletes} of {base} synced files (mass delete paused)")]
    MassDeletePaused {
        /// Synced files the round would delete on the other devices.
        deletes: usize,
        /// Synced files in the base manifest.
        base: usize,
    },
}

/// Hooks the engine calls when a local overwrite or delete has passed
/// its hash guard, so the previous content can become a local
/// version-history snapshot. `old_bytes` are the exact on-disk bytes
/// the guard hashed, read at apply time — implementations must use
/// them, not re-read the file. The app wires this to `delu-doc`'s
/// versions store (the one owner of stamps and pruning — "another
/// device wrote it" forces a snapshot); tests use a recording double.
/// Returning `Err` skips the path dirty, untouched: the engine calls
/// the hook after its hash check and before the conditional write.
pub trait HistoryHook {
    /// Which note each file is, as the host knows it: path to an id that stays with the note
    /// when it is renamed. The ids mean nothing to the engine and never leave this device.
    /// `None`, the default: the host does not know, and a path is its note.
    ///
    /// # Errors
    /// Returning `Err` ends the round: read as unknown, every rename would go out as a delete.
    fn note_ids(&mut self) -> Result<Option<BTreeMap<String, String>>, String> {
        Ok(None)
    }
    /// Called before `path`'s current content is replaced, with the exact bytes the hash check verified.
    ///
    /// # Errors
    /// Returning `Err` skips the path dirty, untouched.
    fn before_overwrite(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String>;
    /// Called before `path` is deleted, with the exact bytes the hash check verified.
    ///
    /// # Errors
    /// Returning `Err` skips the path dirty, untouched.
    fn before_remove(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String>;
    /// A file was given the other devices' spelling of its name, or, where `renamed`, another
    /// name: theirs, or a number (sync-protocol section 4), after [`Self::before_overwrite`] kept its version. Said as it
    /// happens, before the round writes anything, so a round that fails later does not lose it.
    fn after_rename(&mut self, _from: &str, _to: &str, _renamed: bool) {}
    /// Called after `path`'s conditional delete has landed (the file
    /// is gone), with the same bytes `before_remove` saw. Default: no-op.
    /// The app records a removed-note hint here — the post-round pass
    /// acts only on paths whose delete actually landed (R3-B1).
    fn after_remove(&mut self, _path: &str, _old_bytes: &[u8]) {}
    /// Called before a clash merge is written to `path`, with both whole
    /// sides: the local bytes about to be replaced and the other device's
    /// whole text, plus that device's name. The app snapshots both (the
    /// pair the History pick view composes from, §7) — best-effort: the
    /// merge itself already keeps both versions in the note, so a failed
    /// snapshot never fails the round. `local_bytes` is empty when the
    /// file is new. The default does nothing.
    fn on_clash(
        &mut self,
        _path: &str,
        _local_bytes: &[u8],
        _remote_bytes: &[u8],
        _other_device: &str,
    ) {
    }

    /// Called after a write that replaced `path` with text holding a clash
    /// pair, on the device that merged it and on every device that pulls it:
    /// what the note read before, what it reads now, and who else is in the
    /// library. The app works out from the two texts which version was this
    /// device's. The default does nothing.
    fn after_clash_write(
        &mut self,
        _path: &str,
        _old_bytes: &[u8],
        _new_bytes: &[u8],
        _devices: &LibraryDevices,
    ) {
    }
}

/// Who else is in the library, as far as it names the other version of a clash.
///
/// ```
/// assert_eq!(delu_sync::engine::LibraryDevices::default().other, None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryDevices {
    /// The other device's name, where the library has exactly two devices.
    pub other: Option<String>,
    /// Two devices, and never a third: none was ever removed.
    pub never_a_third: bool,
}

/// A history hook that does nothing (tests and headless runs).
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHistory;

impl HistoryHook for NoopHistory {
    fn before_overwrite(&mut self, _path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn before_remove(&mut self, _path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

/// One locally indexed file (stat-skip: unchanged size+mtime means the
/// recorded hash stands and the file is not re-read, §7.4 bounded work).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalIndex {
    /// Hex SHA-256 of the content at index time.
    pub hash: String,
    /// Size in bytes at index time.
    pub size: u64,
    /// Modification time (Unix ms) at index time.
    pub modified_ms: i64,
}

/// Which folder a saved [`SyncState`] is the record of. The state store holds
/// one per device and Library ID, and a device may show the same synced copy
/// in another folder, a copy of one, or an older backup of one: taken for
/// that folder's record, every file it lacks would read as deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMark {
    /// Random, made when the folder was first synced here; the journal's
    /// records carry it.
    pub id: String,
    /// Random, new with every save, and written into the folder before it.
    pub stamp: String,
    /// [`Vault::place`] at the last save.
    pub place: Option<String>,
}

/// Ties each note of `list` to the host's id of its file, where the file at its path is as
/// the list says. One id of the host's to a note, the newest; a note it has none for is tied to
/// none, so it is not asked for again. A tie whose note has left the list goes.
fn tie(
    known: &mut BTreeMap<NoteId, String>,
    list: &BTreeMap<String, ManifestEntry>,
    hosted: &BTreeMap<String, String>,
    files: &BTreeMap<String, LocalFile>,
) {
    let tie_of = |entry: &ManifestEntry| entry.n.iter().find_map(|id| known.get(id));
    let taken: BTreeSet<&str> = list
        .values()
        .filter_map(tie_of)
        .map(String::as_str)
        .collect();
    let mut tied = BTreeMap::new();
    for (path, entry) in list {
        let Some(&id) = entry.n.first() else {
            continue;
        };
        let was = tie_of(entry);
        let here = files.get(path).is_some_and(|file| file.hash == entry.h);
        let now = hosted
            .get(path)
            .filter(|host| here && (was == Some(*host) || !taken.contains(host.as_str())));
        let none = here.then(String::new);
        if let Some(host) = now.or(was).cloned().or(none) {
            tied.insert(id, host);
        }
    }
    *known = tied;
}

/// Persisted per-vault engine state (`state/<vault>` in the state store).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncState {
    /// State layout version (RC2, decision 4): base texts are keyed by
    /// content hash from version 2 on. An older/absent version is
    /// treated as absent state (a fresh first sync); nothing shipped,
    /// so there is no migration.
    #[serde(default)]
    pub version: u32,
    /// The folder this is the record of; in any other, nothing is remembered.
    #[serde(default)]
    pub folder: FolderMark,
    /// Change-feed cursor, stored verbatim (§7.4: opaque to clients).
    pub cursor: String,
    /// Pinned head manifest id (rollback detection, §7.4).
    pub head: Option<String>,
    /// The newest manifest whose whole content this device has held: the
    /// state a merge with an older server may start from.
    #[serde(default)]
    pub applied: Option<String>,
    /// Last-synced snapshot map (the merge base).
    pub snapshot: BTreeMap<String, ManifestEntry>,
    /// The host's id of each note of the last synced list
    /// ([`HistoryHook::note_ids`]), under one of the note's ids; empty where it has none. It
    /// says where a note went, and is never sent.
    #[serde(default)]
    pub known: BTreeMap<NoteId, String>,
    /// Paths the last round could not take, with the hash of the file then
    /// there (empty: none). Until that changes, only a later round's try can
    /// help, so it is not something waiting to be sent.
    #[serde(default)]
    pub refused: BTreeMap<String, String>,
    /// Roster from the newest snapshot manifest folded.
    pub roster: Vec<RosterEntry>,
    /// Highest key epoch seen.
    pub epoch: u16,
    /// Deltas since the last snapshot (snapshot trigger, §7.4).
    pub since_snapshot: usize,
    /// Every manifest blob id ever folded (sealed store keys).
    pub manifest_ids: Vec<String>,
    /// Local file index for stat-skip scans.
    #[serde(default)]
    pub local_index: BTreeMap<String, LocalIndex>,
    /// When the last local scan started (racy-timestamp guard, §7.4 revision).
    #[serde(default)]
    pub last_scan_ms: i64,
    /// The key epoch of the history `snapshot` was synced in: one older than
    /// the newest key's has still to be switched (§7.2). 0 before any removal.
    #[serde(default)]
    pub history: u16,
    /// The heads last synced, each with the hex of its hash: what a new
    /// history must have been made from for `snapshot` to stay the base.
    #[serde(default)]
    pub synced: Vec<(String, String)>,
    /// Notes may have come back with a new history, and no round has said so
    /// yet.
    #[serde(default)]
    pub came_back: bool,
    /// Changes left out because they cannot be read or folded. Looked at
    /// again when something new arrives or the devices or keys change.
    #[serde(default)]
    pub skipped: BTreeSet<String>,
    /// The key and devices this one knew when it last looked at `skipped`
    /// and `missing`.
    #[serde(default)]
    pub skipped_at: String,
    /// One was newly left out, and no round has said so yet.
    #[serde(default)]
    pub unread: bool,
    /// Changes of other devices left out since one of theirs was last read.
    #[serde(default)]
    pub unread_in_a_row: usize,
    /// A change of another device has been read here.
    #[serde(default)]
    pub read_theirs: bool,
    /// Files whose content the server did not have, each with its hash.
    #[serde(default)]
    pub missing: BTreeMap<String, String>,
}

impl Default for SyncState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            folder: FolderMark::default(),
            cursor: "0".into(),
            head: None,
            applied: None,
            snapshot: BTreeMap::new(),
            known: BTreeMap::new(),
            refused: BTreeMap::new(),
            roster: Vec::new(),
            epoch: 0,
            since_snapshot: 0,
            manifest_ids: Vec::new(),
            local_index: BTreeMap::new(),
            last_scan_ms: 0,
            history: 0,
            synced: Vec::new(),
            came_back: false,
            skipped: BTreeSet::new(),
            skipped_at: String::new(),
            unread: false,
            unread_in_a_row: 0,
            read_theirs: false,
            missing: BTreeMap::new(),
        }
    }
}

/// The newest item this device knows the server holds: a change-feed
/// number and the blob stored under it. The feed only grows, so the same
/// server shows that blob under that number for ever.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LastSeen {
    seq: u64,
    blob_id: String,
}

/// What one read of the change feed found.
struct Pulled {
    /// Something new arrived, or the devices or keys changed.
    again: bool,
    graph: BTreeMap<String, GraphManifest>,
    /// Cursor to save.
    cursor: String,
    /// An unknown envelope or manifest version ended the read early.
    stopped: bool,
    /// Rows the device had not read before.
    new_rows: usize,
    /// The feed carried the journaled sealed manifest's row (FI4).
    sealed_acked: bool,
    /// The last row the server showed.
    last: Option<LastSeen>,
    /// The root of a history this device has yet to switch to, as written.
    new_history: Option<GraphManifest>,
    /// Manifests of an older history, read and not applied. Their copies are
    /// kept until the pull is committed, so a try cut short gets further.
    behind: Vec<String>,
}

/// One journalised upload (`journal/<vault>`), saved before the first
/// chunk PUT and after every chunk acknowledgement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalUpload {
    /// Path being uploaded.
    pub path: String,
    /// Hex SHA-256 of the plaintext.
    pub hash: String,
    /// Blob ids sealed for its chunks, in order.
    pub blob_ids: Vec<String>,
    /// Per-chunk acknowledgement flags, aligned with `blob_ids`.
    pub done_chunks: Vec<bool>,
    /// The key epoch the chunks are sealed under: once the key changes, the
    /// file is sealed and sent again.
    #[serde(default)]
    pub epoch: u16,
}

/// The upload/apply journal mirror (RC6, decision 1): durable state is
/// an append-only log of small [`JournalRecord`]s (`journal/<vault>/log/<n>`
/// plus a `journal/<vault>/seq` counter), replayed into this mirror at
/// round start and compacted whenever the full state is saved. The old
/// whole-journal key is no longer read; in-flight uploads simply
/// restart under fresh ids (safe: nothing has shipped).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UploadJournal {
    /// Data uploads in flight or done-not-yet-committed.
    pub uploads: Vec<JournalUpload>,
    /// Sealed manifest blob id awaiting (re)send, when one is prepared.
    pub sealed_manifest: Option<String>,
    /// [`JournalRecord::Sealed`]'s `keep`, for the sealed manifest.
    #[serde(default)]
    pub sealed_keep: Vec<String>,
    /// Per-path apply intents (round transaction): recorded before
    /// writing a path, committed per path, resumed after a crash.
    #[serde(default)]
    pub apply_intents: Vec<ApplyIntent>,
    /// Next journal sequence number (mirror only, never serialized).
    #[serde(skip)]
    pub seq: u64,
    /// Base entries established by commit records, replayed onto the
    /// loaded base at round start (FM1; mirror only, cleared when the
    /// journal compacts after a state save that includes them).
    #[serde(skip)]
    pub committed_bases: Vec<(String, Option<ManifestEntry>)>,
    /// The heads the last recorded round folded (mirror only, as above).
    #[serde(skip)]
    pub(crate) synced: Option<Vec<(String, String)>>,
    /// First live journal sequence (compaction start marker, FM3;
    /// mirror only, never serialized).
    #[serde(skip)]
    pub base: u64,
}

/// A journal record as stored, with the folder it was written for.
#[derive(Debug, Serialize, Deserialize)]
struct JournalEntry {
    folder: String,
    record: JournalRecord,
}

/// One durable journal record (RC6 append-only journal): one small
/// record per intent, commit, upload start/progress, or sealed manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum JournalRecord {
    /// An apply intent, recorded before the path is written.
    Intent(ApplyIntent),
    /// A per-path commit: base text stored, path applied as one unit.
    /// `entry` is the base entry the commit establishes (none for a
    /// delete commit), replayed onto the base after a kill (FM1).
    Commit {
        /// The committed path.
        path: String,
        /// The base entry established by the commit, if any.
        entry: Option<ManifestEntry>,
    },
    /// An intent dropped without committing (refused or superseded).
    DropIntent {
        /// The dropped path.
        path: String,
    },
    /// An upload entry (start, or progress after a chunk ack).
    Upload(JournalUpload),
    /// The heads a round folded, recorded before anything of them reaches the
    /// base.
    Synced {
        /// Each head with the hex hash of its envelope.
        heads: Vec<(String, String)>,
    },
    /// A sealed manifest prepared and about to be PUT.
    Sealed {
        /// Its blob id.
        blob: String,
        /// Names, folded, whose base entry stays when the change is applied: this device
        /// could not write what it says of them.
        #[serde(default)]
        keep: Vec<String>,
    },
}

impl UploadJournal {
    /// Applies one replayed (or freshly appended) record to the mirror.
    fn apply_record(&mut self, record: JournalRecord) {
        match record {
            JournalRecord::Intent(intent) => {
                self.apply_intents.retain(|i| i.path != intent.path);
                self.apply_intents.push(intent);
            }
            JournalRecord::Commit { path, entry } => {
                if let Some(intent) = self.apply_intents.iter_mut().find(|i| i.path == path) {
                    intent.committed = true;
                }
                self.committed_bases.push((path, entry));
            }
            JournalRecord::DropIntent { path } => {
                self.apply_intents.retain(|i| i.path != path);
            }
            JournalRecord::Upload(upload) => {
                match self
                    .uploads
                    .iter_mut()
                    .find(|u| u.path == upload.path && u.hash == upload.hash)
                {
                    Some(existing) => *existing = upload,
                    None => self.uploads.push(upload),
                }
            }
            JournalRecord::Synced { heads } => {
                self.synced = Some(heads);
            }
            JournalRecord::Sealed { blob, keep } => {
                self.sealed_manifest = Some(blob);
                self.sealed_keep = keep;
            }
        }
    }
}
/// One in-flight apply intent: the resulting content hash the file will
/// have (empty for a delete), the conflict-copy path when planned, the
/// remote entry the plan was made against, and the copy's content hash
/// (RC3). An intent is honoured only against that exact remote entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyIntent {
    /// The path being applied.
    pub path: String,
    /// Hash the file will have after the write (empty for a delete).
    pub hash: String,
    /// Conflict-copy path written beside it, when planned.
    pub copy_path: Option<String>,
    /// Remote entry the plan was made against (none for a delete).
    #[serde(default)]
    pub remote: Option<ManifestEntry>,
    /// Content hash the conflict copy will have, when planned.
    #[serde(default)]
    pub copy_hash: Option<String>,
    /// The per-path commit record reached the journal (in-memory replay
    /// flag; the commit record itself is what makes it durable).
    #[serde(default)]
    pub committed: bool,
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

/// One clash pair a merge wrote into a note this round, for the app to
/// snapshot (§7): both versions as they landed in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashRecord {
    /// The path.
    pub path: String,
    /// The version between the open token and the divider (for a property
    /// clash: the other device's entry lines).
    pub first: String,
    /// The version between the divider and the close token (empty for a
    /// property clash).
    pub second: String,
}

/// Appends one clash record per clash pair the planner produced for `path`.
/// The planner carries the spans it merged (L2), so pairs already present in
/// both sides are not re-reported every round.
fn record_spans(
    clashes: &mut Vec<ClashRecord>,
    path: &str,
    spans: &[crate::resolve::ClashConflict],
) {
    for clash in spans {
        clashes.push(ClashRecord {
            path: path.to_string(),
            first: clash.first.clone(),
            second: clash.second.clone(),
        });
    }
}

/// Why a path was skipped this round (FM4): the status line can tell
/// "retry later" from "this file never syncs".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// The file changed during the round (hash guard): left dirty,
    /// retried next round.
    ChangedDuringRound,
    /// The history hook refused (its pre-sync snapshot could not be
    /// taken — full disk, broken History folder): left dirty and
    /// retried next round, but named honestly so a full disk does not
    /// read as endless "changed during round" (L2).
    HistoryRefused,
    /// Entry bytes failed size, chunk-count, or hash checks: this
    /// entry never syncs as-is.
    BadEntry,
    /// An unknown envelope/manifest/data version was met (the push
    /// also stops, §7.3).
    UnknownVersion,
    /// The path itself cannot be written here (refused by the vault
    /// port): skipped with this reason, round continues (FI5).
    UnwritablePath,
    /// The system refuses a file of this name.
    NameNotAllowed,
    /// The disk already holds a file whose name differs only in capitals or accents.
    NameTaken,
}

/// Why the vault port did not take a path.
fn refused(error: &PortError) -> SkipReason {
    match error {
        PortError::Changed(_) => SkipReason::ChangedDuringRound,
        PortError::NameNotAllowed(_) | PortError::Path(_) => SkipReason::NameNotAllowed,
        _ => SkipReason::UnwritablePath,
    }
}

/// One skipped path with its reason (FM4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipRecord {
    /// The skipped path.
    pub path: String,
    /// Why it was skipped.
    pub reason: SkipReason,
}

/// Whether `heads` were made from all this device last `synced`, named by id and hash: only
/// then does an id at another path mean the note was moved. Where the history is new, restored
/// or cut off, it cannot be told.
fn descends(
    graph: &BTreeMap<String, GraphManifest>,
    heads: &[String],
    synced: &[(String, String)],
) -> bool {
    let behind = reachable_from(graph, heads);
    synced.iter().all(|(id, hash)| {
        behind.contains(id)
            && graph
                .get(id)
                .is_none_or(|node| hex_encode(&node.hash) == *hash)
    })
}

/// Each of `heads` with the hash of its envelope, as `synced` keeps them.
fn named_heads(graph: &BTreeMap<String, GraphManifest>, heads: &[String]) -> Vec<(String, String)> {
    heads
        .iter()
        .filter_map(|id| Some((id.clone(), hex_encode(&graph.get(id)?.hash))))
        .collect()
}

/// A root the server hands over that carries no signature, does not open or
/// does not read is refused like any other that is not the record's: without
/// it there is no history to follow.
fn refused_root(error: EngineError) -> EngineError {
    match error {
        EngineError::Manifest(ManifestError::UnknownVersion(_))
        | EngineError::Crypto(delu_crypt::Error::UnknownVersion(_)) => error,
        EngineError::Manifest(_) | EngineError::Crypto(_) => EngineError::RootRefused,
        error => error,
    }
}

/// Whether this is one change or blob the server does not have or that cannot
/// be opened: a problem of that change or file, never of the round. Bytes from
/// a newer version are not: they say to update.
fn is_unreadable(error: &EngineError) -> bool {
    match error {
        EngineError::Manifest(ManifestError::UnknownVersion(_))
        | EngineError::Crypto(delu_crypt::Error::UnknownVersion(_)) => false,
        EngineError::Manifest(_) | EngineError::Crypto(_) => true,
        EngineError::Client(ClientError::Rejected { status, code, .. }) => {
            *status == 404 && code == "not_found"
        }
        _ => false,
    }
}

/// Records one skipped path in both report lists (FM4).
fn record_skip(
    skipped_dirty: &mut Vec<String>,
    skip_reasons: &mut Vec<SkipRecord>,
    path: &str,
    reason: SkipReason,
) {
    skipped_dirty.push(path.to_string());
    skip_reasons.push(SkipRecord {
        path: path.to_string(),
        reason,
    });
}
/// The server's refusal of a waiting change (429, 507 or another 5xx).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// HTTP status.
    pub status: u16,
    /// Machine code from the server's error body.
    pub code: String,
    /// `Retry-After` seconds when the server sent one.
    pub retry_after_secs: Option<u64>,
}

/// How far a round has got in moving files, up or down. A later round counts the files an
/// earlier one sent as done, so an upload goes on rather than starting again.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FileProgress {
    /// Files moved.
    pub done: usize,
    /// Files this round set out to move.
    pub total: usize,
}

/// What one sync round did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each says one thing about the round, and any mix can happen"
)]
pub struct RoundReport {
    /// Change-feed rows processed this round.
    pub pulled: usize,
    /// The files this round set out to upload, when there were any.
    pub upload: Option<FileProgress>,
    /// The manifest this round published (or resent), when it published.
    pub published: Option<BlobId>,
    /// Conflicts from the merge planner.
    pub conflicts: Vec<ConflictRecord>,
    /// Clash pairs written into merged notes this round.
    pub clashes: Vec<ClashRecord>,
    /// Paths skipped because they changed while applying (left dirty).
    pub skipped_dirty: Vec<String>,
    /// Every skipped path with why it was skipped (FM4).
    pub skip_reasons: Vec<SkipRecord>,
    /// An unknown envelope/manifest version stopped the push (§7.3).
    pub stopped_unknown_version: bool,
    /// A sealed manifest is still pending resend (the server refused
    /// the resend): the pull committed, nothing was published, and the
    /// status line can show the pending push (RC7, decision 6).
    pub pending_push: bool,
    /// What the server answered to that resend; `None` when no answer came.
    pub refusal: Option<Refusal>,
    /// Some of the app's own files were left for another round, which can start at once.
    pub more: bool,
    /// Head after the round.
    pub head: Option<BlobId>,
    /// Device name that published the remote head this round (H3: the
    /// aggregated deleted-notes notice names it).
    pub their_device: String,
    /// Paths a remote delete removed locally this round (H3: the app moved
    /// them to the Trash and says so in one aggregated notice).
    pub remote_deletes: Vec<String>,
    /// Notes may have come back after a device was removed, on a device that
    /// heard of it late. Nothing was deleted. Said once, by the first round
    /// that gets to the end of its work.
    pub came_back: bool,
    /// A change could not be read and was left out. Said once.
    pub unread: bool,
    /// Nothing of the other devices is arriving: the changes they sent last
    /// cannot be read. Unlike `unread`, said by every round until one of
    /// theirs is read again. One bad change after good ones is not this.
    pub nothing_read: bool,
    /// Files whose content the server does not have, not said before. Each was
    /// left as it is here.
    pub missing: Vec<String>,
    /// Set while the key change a Recover owes is not made: the round read,
    /// and sent nothing.
    pub key_owed: Option<KeyOwed>,
    /// Devices the server signed out when this round made that change, beyond
    /// those signed out at the Recover: one let in since gets no key.
    pub signed_out: Vec<String>,
    /// Each path the round wrote or removed, as it left it, and each it sent,
    /// as it was when read: a watcher that reports one is not reporting an edit.
    pub written: Vec<Written>,
}

/// What a round left at a path it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The path, relative to the library.
    pub path: String,
    /// The size and time of the file there; `None` when the round removed it.
    pub left: Option<Meta>,
}

/// Why the key change a Recover owes could not be made (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyOwed {
    /// The server has no room left.
    ServerFull,
    /// The recovery key was used on another device since.
    RecoveredElsewhere,
    /// The server refused it or could not be reached, or what it holds could
    /// not be read.
    NotMade,
}

impl KeyOwed {
    fn of(error: &EngineError) -> Self {
        match error {
            _ if is_no_room(error) => Self::ServerFull,
            EngineError::Client(ClientError::RecoveredElsewhere) => Self::RecoveredElsewhere,
            EngineError::Client(ClientError::Rejected { code, .. })
                if code == "recover_waiting" =>
            {
                Self::RecoveredElsewhere
            }
            _ => Self::NotMade,
        }
    }
}

/// The files this round would delete on the other devices: synced
/// files gone from this folder and unchanged elsewhere (an edit there
/// beats the delete, §4). A file whose bytes now sit under a new name
/// was renamed or moved, not deleted.
fn outgoing_deletes<'a>(
    base: &'a BTreeMap<String, ManifestEntry>,
    local: &BTreeMap<String, LocalFile>,
    theirs: &BTreeMap<String, ManifestEntry>,
) -> Vec<&'a str> {
    let mut moved: HashMap<&str, usize> = HashMap::new();
    for (path, file) in local {
        if !base.contains_key(path) {
            *moved.entry(file.hash.as_str()).or_default() += 1;
        }
    }
    base.iter()
        .filter(|(path, entry)| {
            !local.contains_key(*path) && theirs.get(*path).is_some_and(|t| t.h == entry.h)
        })
        .filter(|(_, entry)| match moved.get_mut(entry.h.as_str()) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        })
        .map(|(path, _)| path.as_str())
        .collect()
}

/// Whether `path` is one the person sees in the folder: a note or a file
/// of theirs, not one in a hidden folder (`.delu/`, `.assets/`).
fn is_shown(path: &str) -> bool {
    !path.split('/').any(|part| part.starts_with('.'))
}

/// The deletes and the synced files they are counted against, when this
/// round would delete all or most of them. The shown files are judged on
/// their own first: a file manager that removes every note leaves the
/// hidden folders, which must not make up for the notes.
fn mass_delete(
    outgoing: &[&str],
    base: &BTreeMap<String, ManifestEntry>,
    local: &BTreeMap<String, LocalFile>,
) -> Option<(usize, usize)> {
    let counted: [fn(&str) -> bool; 2] = [is_shown, |_| true];
    counted.into_iter().find_map(|counts| {
        let gone = outgoing.iter().filter(|path| counts(path)).count();
        let synced = base.keys().filter(|path| counts(path)).count();
        let none_left = !local.keys().any(|path| counts(path));
        let every = gone > 0 && (gone == synced || none_left);
        let most = gone >= MOST_DELETES_FLOOR && gone * 2 > synced;
        (every || most).then_some((gone, synced))
    })
}

/// The device list as this device last read it, with each device's name and
/// when it was added; empty before a first round. It reads the saved state and
/// asks the server nothing.
///
/// # Errors
/// [`EngineError::Port`] when the state store does not answer,
/// [`EngineError::BadState`] for state that does not decode.
pub async fn listed_devices(
    state_store: &(dyn SyncStateStore + Send + Sync),
    vault: delu_crypt::VaultId,
) -> Result<Vec<RosterEntry>, EngineError> {
    let Some(bytes) = state_store.get(&state_key(vault)).await? else {
        return Ok(Vec::new());
    };
    let state: SyncState = serde_json::from_slice(&bytes).map_err(|_| EngineError::BadState)?;
    Ok(state.roster)
}

/// The head a device signs into the invite of the next one (sync-clearing.md
/// §5): the newest it has pinned, which the new device then has to be shown.
/// One that has synced nothing yet gives the one it has. A head saved of a
/// history from before the last removal is left behind with it, and a new
/// device may not be able to tell: then the root of the new one.
///
/// # Errors
/// [`ClientError::NotSyncedYet`] when this device has none of them (one back by
/// the recovery key, before its first round), [`ClientError::Port`] when the
/// state store does not answer, [`ClientError::BadResponse`] for saved state
/// that does not decode.
pub async fn approver_head(
    state_store: &(dyn SyncStateStore + Send + Sync),
    session: &VaultSession,
) -> Result<BlobId, ClientError> {
    let saved = match state_store.get(&state_key(session.vault_id)).await? {
        Some(bytes) => {
            let state: SyncState =
                serde_json::from_slice(&bytes).map_err(|_| ClientError::BadResponse)?;
            (state.version == STATE_VERSION)
                .then_some(state)
                .and_then(|state| Some((state.head?, state.history)))
        }
        None => None,
    };
    let Some((head, history)) = saved else {
        return session.head_manifest_id.ok_or(ClientError::NotSyncedYet);
    };
    match session.trust.history {
        Some(start) if history < start.epoch => Ok(start.root.blob_id),
        _ => head.parse().map_err(|_| ClientError::BadResponse),
    }
}

/// The one key that is not a vault's: see `SyncEngine::mark_path`.
const MARK_NAME_KEY: &str = "folder-mark-name";

fn state_key(vault: delu_crypt::VaultId) -> String {
    format!("state/{vault}")
}

fn scan_key(vault: delu_crypt::VaultId) -> String {
    format!("scan/{vault}")
}

fn journal_seq_key(vault: delu_crypt::VaultId) -> String {
    format!("journal/{vault}/seq")
}

fn journal_log_key(vault: delu_crypt::VaultId, seq: u64) -> String {
    format!("journal/{vault}/log/{seq:020}")
}

fn journal_base_key(vault: delu_crypt::VaultId) -> String {
    format!("journal/{vault}/base")
}

/// Under `journal/`, so it goes when the rest of the vault's state goes.
fn seen_key(vault: delu_crypt::VaultId) -> String {
    format!("journal/{vault}/seen")
}

fn sealed_key(vault: delu_crypt::VaultId, blob: &str) -> String {
    format!("sealed/{vault}/{blob}")
}

/// Base-text store key, by content hash (RC2): a base text cannot sit
/// under the wrong entry, and reads verify the hash before use.
fn base_key(vault: delu_crypt::VaultId, entry_hash: &str) -> String {
    format!("base/{vault}/{entry_hash}")
}

/// Largest file the engine will materialize from manifest chunks (1 GiB).
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// Chunk size for uploads (1 MiB, §7.4).
const CHUNK_BYTES: usize = 1024 * 1024;
/// Most chunks an entry may list (1 GiB at 1 MiB chunks, §7.4 RC7): an
/// entry over the cap is refused for its path before fetching.
const MAX_CHUNKS: usize = 1024;
/// Snapshot trigger: deltas since the last snapshot (§7.4).
const SNAPSHOT_AFTER_DELTAS: usize = 100;
/// The most of the app's own files one round sends, so that a note written meanwhile does not
/// wait for all of them.
const OWN_FILES_A_ROUND: usize = 50;

/// The largest summary of a library, encoded (§7.4).
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

/// Per-round cap on frontier-walk fetches (I3): past it the fold falls
/// into the gap refold instead of walking further this round.
const REFETCH_WALK_CAP: usize = 512;

/// Current persisted-state layout version (see [`SyncState::version`]).
pub const STATE_VERSION: u32 = 3;

/// Outcome of a refetch batch (prune design A, P4).
#[derive(Debug, Clone, PartialEq, Eq)]
enum RefetchOutcome {
    /// Number of manifests fetched and stored.
    Fetched(usize),
    /// The server cannot give a named manifest, which one unless the walk was
    /// cut short: gap rule.
    Gap(Option<String>),
}

/// Whose change from a newer version does not stop a read.
enum PassedOver {
    /// These devices': they are being removed.
    These(BTreeSet<[u8; 16]>),
    /// Every device's but these: after a Recover only a kept one's counts.
    AllBut(BTreeSet<[u8; 16]>),
}

/// What reading one change came to.
enum Took {
    /// Read, or left out as unreadable.
    Done,
    /// Sealed before the history now read started.
    Behind,
    /// From a newer version: nothing is sent.
    Newer,
}

/// Leaves out a change the server cannot give, and all that is built on it.
fn leave_out(id: String, state: &mut SyncState, graph: &mut BTreeMap<String, GraphManifest>) {
    state.unread |= state.skipped.insert(id);
    drop_unfoldable(graph, &mut state.skipped, false);
    state.manifest_ids.retain(|id| !state.skipped.contains(id));
}

/// The sync engine: one device's round trips against one vault.
pub struct SyncEngine<'a, V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> {
    http: &'a (dyn HttpClient + Send + Sync),
    secrets: &'a (dyn SecretStore + Send + Sync),
    vault: &'a V,
    state_store: &'a (dyn SyncStateStore + Send + Sync),
    clock: &'a (dyn Clock + Send + Sync),
    rng: &'a mut R,
    history: H,
    config: ClientConfig,
    session: VaultSession,
    read_only: bool,
    blob_cache: HashMap<BlobId, Vec<u8>>,
    /// Content hashes not asked for again this round: the server did not have
    /// them and nothing has arrived since.
    known_missing: BTreeSet<String>,
    /// Paths found without content this round, with their hashes.
    lost: BTreeMap<String, String>,
    /// Any file was read-for-hash during the latest scan (FM12: the
    /// scan timestamp is persisted only then, so settled idle rounds
    /// write nothing).
    scan_rehashed: bool,
    /// The mass-delete guard override (see
    /// [`EngineError::MassDeletePaused`]): set after the user
    /// confirms an empty-library delete.
    allow_mass_delete: bool,
    /// The [`FolderMark::id`] of the saved record, once it is known to be
    /// this folder's.
    folder: Option<String>,
    /// The device list the round's merged heads name.
    listed: Vec<RosterEntry>,
    /// What the running round wrote, for [`RoundReport::written`].
    written: Vec<Written>,
    /// Told how far the running round has got, after every file.
    progress: Option<&'a (dyn Fn(FileProgress) + Send + Sync)>,
}

impl<'a, V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'a, V, R, H> {
    /// Builds an engine for an enrolled session. `read_only` is the §2
    /// data-epoch input: pull and apply still run, nothing is pushed.
    // Reason: every port and the session are required inputs; a builder would only hide them.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: &'a (dyn HttpClient + Send + Sync),
        secrets: &'a (dyn SecretStore + Send + Sync),
        vault: &'a V,
        state_store: &'a (dyn SyncStateStore + Send + Sync),
        clock: &'a (dyn Clock + Send + Sync),
        rng: &'a mut R,
        history: H,
        config: ClientConfig,
        session: VaultSession,
        read_only: bool,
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
            // A library read only up to a record that does not open takes
            // nothing from this device.
            read_only: read_only || session.newer_missing,
            session,
            blob_cache: HashMap::new(),
            known_missing: BTreeSet::new(),
            lost: BTreeMap::new(),
            scan_rehashed: false,
            allow_mass_delete: false,
            folder: None,
            listed: Vec::new(),
            written: Vec::new(),
            progress: None,
        }
    }

    /// Has `told` called as a round moves each file. It runs inside the round: keep it cheap.
    pub fn set_on_progress(&mut self, told: &'a (dyn Fn(FileProgress) + Send + Sync)) {
        self.progress = Some(told);
    }

    fn tell(&self, progress: FileProgress) {
        if let Some(told) = self.progress {
            told(progress);
        }
    }

    /// Allow the next rounds to delete every synced file, or most of
    /// them, on the other devices (the person confirmed the deletes).
    pub fn set_allow_mass_delete(&mut self, allow: bool) {
        self.allow_mass_delete = allow;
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

    /// The record as stored, whichever folder it is of.
    async fn stored_state(&self) -> Result<SyncState, EngineError> {
        let Some(bytes) = self
            .state_store
            .get(&state_key(self.session.vault_id))
            .await?
        else {
            return Ok(SyncState::default());
        };
        let state: SyncState = serde_json::from_slice(&bytes).map_err(|_| EngineError::BadState)?;
        // Older layout (RC2 decision 4): treated as absent, a fresh first
        // sync. Nothing has shipped; no migration. A NEWER build's state
        // (FM9) is refused, never overwritten by this older build.
        match state.version.cmp(&STATE_VERSION) {
            std::cmp::Ordering::Greater => Err(EngineError::BadState),
            std::cmp::Ordering::Equal => Ok(state),
            std::cmp::Ordering::Less => Ok(SyncState::default()),
        }
    }

    /// The file in the folder that holds [`FolderMark::stamp`], named by a
    /// random id kept beside this device's records (a new key or identity
    /// leaves it): a folder another tool copies between two devices keeps
    /// both marks apart. Under `.delu/library/` it is neither synced nor in
    /// git. `None` before this device has marked a folder.
    async fn mark_path(&self) -> Result<Option<VaultPath>, EngineError> {
        let Some(device) = self.state_store.get(MARK_NAME_KEY).await? else {
            return Ok(None);
        };
        let device = std::str::from_utf8(&device).map_err(|_| EngineError::BadState)?;
        VaultPath::new(format!(".delu/library/sync-mark-{device}"))
            .map(Some)
            .map_err(|_| EngineError::BadState)
    }

    /// Whether `state` was last saved for this folder: the folder is at the
    /// path the record was saved at and holds the stamp saved with it. A folder
    /// moved, renamed or copied is new to this device, so its first sync keeps
    /// both sides.
    async fn is_this_folder(&self, state: &SyncState) -> Result<bool, EngineError> {
        let stamp = state.folder.stamp.as_bytes();
        if stamp.is_empty() || state.folder.place != self.vault.place() {
            return Ok(false);
        }
        let Some(path) = self.mark_path().await? else {
            return Ok(false);
        };
        match self.vault.read(&path).await {
            Ok(mark) => Ok(mark.split(|b| *b == b'\n').any(|line| line == stamp)),
            Err(PortError::NotFound(_)) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// What is remembered of this folder: the saved record when it is this
    /// folder's, else nothing but the device list, which is the server's.
    async fn load_state(&self) -> Result<SyncState, EngineError> {
        let mut state = self.stored_state().await?;
        if self.folder.is_none() && !self.is_this_folder(&state).await? {
            return Ok(SyncState {
                roster: state.roster,
                ..SyncState::default()
            });
        }
        // FM12: the scan timestamp also lives under its own key, so an
        // idle round can advance it without rewriting the full state.
        if let Ok(Some(bytes)) = self.state_store.get(&scan_key(self.session.vault_id)).await
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(scan_ms) = text.trim().parse::<i64>()
        {
            state.last_scan_ms = state.last_scan_ms.max(scan_ms);
        }
        Ok(state)
    }

    fn mint_note_id(&mut self) -> Result<NoteId, EngineError> {
        let mut bytes = [0u8; 8];
        self.rng.fill(&mut bytes)?;
        Ok(NoteId::from_bytes(bytes))
    }

    fn token(&mut self) -> Result<String, EngineError> {
        let mut bytes = [0u8; 16];
        self.rng.fill(&mut bytes)?;
        Ok(hex_encode(&bytes))
    }

    /// Makes the saved record this folder's before anything of this folder is
    /// written to it or to the journal. Another folder's is forgotten.
    async fn claim(&mut self) -> Result<String, EngineError> {
        if let Some(id) = &self.folder {
            return Ok(id.clone());
        }
        let stored = self.stored_state().await?;
        if self.is_this_folder(&stored).await? {
            self.folder = Some(stored.folder.id.clone());
            return Ok(stored.folder.id);
        }
        let id = self.token()?;
        self.folder = Some(id.clone());
        self.state_store
            .delete(&scan_key(self.session.vault_id))
            .await?;
        let fresh = SyncState {
            roster: stored.roster,
            ..SyncState::default()
        };
        // No stamp of the record being forgotten goes into this folder.
        self.write_state(fresh, None).await?;
        Ok(id)
    }

    /// Writes a new stamp into the folder, then stores `state` with it.
    /// `before` is the stamp of this folder's record being replaced: the
    /// folder holds both, so a stop between the two writes leaves the record
    /// that is there still this folder's.
    async fn write_state(
        &mut self,
        mut state: SyncState,
        before: Option<String>,
    ) -> Result<(), EngineError> {
        state.folder = FolderMark {
            id: self.folder.clone().unwrap_or_default(),
            stamp: self.token()?,
            place: self.vault.place(),
        };
        let mut mark = state.folder.stamp.clone();
        if let Some(before) = before {
            mark.push('\n');
            mark.push_str(&before);
        }
        let bytes = serde_json::to_vec(&state).map_err(|_| EngineError::BadState)?;
        if self.state_store.get(MARK_NAME_KEY).await?.is_none() {
            let name = self.token()?;
            self.state_store.put(MARK_NAME_KEY, name.as_bytes()).await?;
        }
        let path = self.mark_path().await?.ok_or(EngineError::BadState)?;
        self.vault.write(&path, mark.as_bytes()).await?;
        self.state_store
            .put(&state_key(self.session.vault_id), &bytes)
            .await?;
        Ok(())
    }

    /// Saves the full state, skipping the write when nothing but the
    /// scan timestamp changed (RC6: idle rounds write nothing).
    async fn save_state(&mut self, state: &SyncState) -> Result<(), EngineError> {
        let id = self.claim().await?;
        let mut before = None;
        // FM12: persist an advanced scan timestamp under its own key
        // when this round rehashed files, even when the full state is
        // unchanged (settled idle rounds write nothing).
        if self.scan_rehashed && state.last_scan_ms > 0 {
            let stored_scan = match self.state_store.get(&scan_key(self.session.vault_id)).await {
                Ok(Some(bytes)) => std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| text.trim().parse::<i64>().ok())
                    .unwrap_or(0),
                _ => 0,
            };
            if state.last_scan_ms > stored_scan {
                self.state_store
                    .put(
                        &scan_key(self.session.vault_id),
                        state.last_scan_ms.to_string().as_bytes(),
                    )
                    .await?;
                self.scan_rehashed = false;
            }
        }
        if let Some(existing) = self
            .state_store
            .get(&state_key(self.session.vault_id))
            .await?
            && let Ok(mut previous) = serde_json::from_slice::<SyncState>(&existing)
        {
            let mut current = state.clone();
            previous.last_scan_ms = 0;
            current.last_scan_ms = 0;
            let replaced = std::mem::take(&mut previous.folder);
            current.folder = FolderMark::default();
            if previous == current {
                return Ok(());
            }
            before = (replaced.id == id).then_some(replaced.stamp);
        }
        self.write_state(state.clone(), before).await
    }

    /// Saves state, then compacts the journal to its live records
    /// (decision 1: kill safety rides on the journal between saves).
    async fn save_state_and_compact(
        &mut self,
        state: &SyncState,
        journal: &mut UploadJournal,
    ) -> Result<(), EngineError> {
        self.save_state(state).await?;
        self.compact_journal(journal).await
    }

    /// Replays the append-only journal into its mirror (RC6).
    async fn load_journal(&self) -> Result<UploadJournal, EngineError> {
        let mut mirror = UploadJournal::default();
        // Records written for another folder say nothing about this one.
        let folder = if let Some(id) = &self.folder {
            Some(id.clone())
        } else {
            let stored = self.stored_state().await?;
            self.is_this_folder(&stored)
                .await?
                .then_some(stored.folder.id)
        };
        // FM2: the journal is advisory — a bad counter or unparseable
        // record is dropped and the round replans, never a permanent
        // "sync state is malformed" loop. (A torn tail sits above the
        // counter by construction; damage below it is skipped here.)
        let counter = match self
            .state_store
            .get(&journal_seq_key(self.session.vault_id))
            .await?
        {
            Some(bytes) => std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0),
            None => 0,
        };
        let base = match self
            .state_store
            .get(&journal_base_key(self.session.vault_id))
            .await?
        {
            Some(bytes) => std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0),
            None => 0,
        }
        .min(counter);
        for seq in base..counter {
            let Some(bytes) = self
                .state_store
                .get(&journal_log_key(self.session.vault_id, seq))
                .await?
            else {
                continue;
            };
            if let Ok(entry) = serde_json::from_slice::<JournalEntry>(&bytes)
                && folder.as_ref() == Some(&entry.folder)
            {
                mirror.apply_record(entry.record);
            }
        }
        mirror.base = base;
        mirror.seq = counter;
        Ok(mirror)
    }

    /// Appends one small record to the journal and mirrors it (RC6):
    /// the record lands at `seq`, then the counter advances past it. A
    /// crash between the two leaves an orphan the replay ignores.
    async fn append_journal(
        &mut self,
        journal: &mut UploadJournal,
        record: JournalRecord,
    ) -> Result<(), EngineError> {
        let entry = JournalEntry {
            folder: self.claim().await?,
            record,
        };
        let bytes = serde_json::to_vec(&entry).map_err(|_| EngineError::BadState)?;
        let seq = journal.seq;
        self.state_store
            .put(&journal_log_key(self.session.vault_id, seq), &bytes)
            .await?;
        journal.apply_record(entry.record);
        journal.seq = seq + 1;
        self.state_store
            .put(
                &journal_seq_key(self.session.vault_id),
                journal.seq.to_string().as_bytes(),
            )
            .await?;
        Ok(())
    }

    /// Compacts the journal after a state save (RC6, decision 1; FM3
    /// crash-safe order): live records (open intents, in-flight
    /// uploads, a pending sealed manifest) are appended at fresh
    /// sequence numbers first, then the start marker (`base`) moves
    /// past the old range, then the old keys are deleted. A crash in
    /// any window replays a consistent range: old records plus any
    /// appended live duplicates (replay is idempotent), or live
    /// records only — a pending sealed manifest is never lost.
    async fn compact_journal(&mut self, journal: &mut UploadJournal) -> Result<(), EngineError> {
        let live_intents: Vec<ApplyIntent> = journal
            .apply_intents
            .iter()
            .filter(|intent| !intent.committed)
            .cloned()
            .collect();
        let live_uploads = journal.uploads.clone();
        let live_sealed = journal.sealed_manifest.clone();
        let old_base = journal.base;
        let old_end = journal.seq;
        if old_end == old_base
            && live_intents.is_empty()
            && live_uploads.is_empty()
            && live_sealed.is_none()
        {
            return Ok(());
        }
        for intent in &live_intents {
            self.append_journal(journal, JournalRecord::Intent(intent.clone()))
                .await?;
        }
        for upload in &live_uploads {
            self.append_journal(journal, JournalRecord::Upload(upload.clone()))
                .await?;
        }
        if let Some(blob) = &live_sealed {
            let keep = journal.sealed_keep.clone();
            let sealed = JournalRecord::Sealed {
                blob: blob.clone(),
                keep,
            };
            self.append_journal(journal, sealed).await?;
        }
        journal.apply_intents.retain(|intent| !intent.committed);
        self.state_store
            .put(
                &journal_base_key(self.session.vault_id),
                old_end.to_string().as_bytes(),
            )
            .await?;
        journal.base = old_end;
        journal.committed_bases.clear();
        journal.synced = None;
        for seq in old_base..old_end {
            self.state_store
                .delete(&journal_log_key(self.session.vault_id, seq))
                .await?;
        }
        Ok(())
    }

    /// One signed GET; success body bytes, server refusals as `ClientError`.
    async fn signed_get(&mut self, path: &str) -> Result<Vec<u8>, EngineError> {
        let identity = self.session.identity.cloned();
        let response = self
            .client()?
            .call_for_engine(HttpMethod::Get, path, b"", Some(&identity), false)
            .await?;
        Ok(response.body)
    }

    /// Keeps the manifests among `ids` that are not kept yet, read several to
    /// a reply (§7.5 "Batched reads"). Only what passes the signature check is
    /// kept. Anything else (not there, from a newer version, not signed) is
    /// left to the read of it alone, which says what that means where it is
    /// needed.
    async fn fetch_manifests(&mut self, ids: &[BlobId]) -> Result<(), EngineError> {
        let vault_id = self.session.vault_id;
        let mut wanted = Vec::new();
        for id in ids {
            let key = sealed_key(vault_id, &id.to_string());
            if self.state_store.get(&key).await?.is_none() {
                wanted.push(*id);
            }
        }
        let path = format!("/v1/vaults/{vault_id}/blobs:get");
        let mut left = wanted.as_slice();
        while !left.is_empty() {
            let asked = left.get(..BLOBS_PER_READ).unwrap_or(left);
            let ids: Vec<String> = asked.iter().map(ToString::to_string).collect();
            let body = serde_json::json!({ "ids": ids }).to_string();
            let identity = self.session.identity.cloned();
            let reply = self
                .client()?
                .call_for_engine(
                    HttpMethod::Post,
                    &path,
                    body.as_bytes(),
                    Some(&identity),
                    false,
                )
                .await?
                .body;
            let entries =
                blobs_reply(&reply, asked).ok_or(EngineError::Client(ClientError::BadResponse))?;
            for (blob_id, bytes) in asked.iter().zip(&entries) {
                if let Some(bytes) = bytes
                    && matches!(self.check_arrived(*blob_id, bytes), Ok(true))
                {
                    let key = sealed_key(vault_id, &blob_id.to_string());
                    self.state_store.put(&key, bytes).await?;
                }
            }
            left = left.get(entries.len()..).unwrap_or_default();
        }
        Ok(())
    }

    /// One signed PUT of envelope bytes; the reply's feed number becomes
    /// the last one seen.
    async fn signed_put(&mut self, blob_id: BlobId, body: &[u8]) -> Result<(), EngineError> {
        let identity = self.session.identity.cloned();
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        let response = self
            .client()?
            .call_for_engine(HttpMethod::Put, &path, body, Some(&identity), false)
            .await?;
        let seq = serde_json::from_slice::<serde_json::Value>(&response.body)
            .ok()
            .and_then(|reply| reply["seq"].as_u64());
        self.raise_seen(seq.map(|seq| LastSeen {
            seq,
            blob_id: blob_id.to_string(),
        }))
        .await
    }

    async fn load_seen(&self) -> Result<Option<LastSeen>, EngineError> {
        let Some(bytes) = self
            .state_store
            .get(&seen_key(self.session.vault_id))
            .await?
        else {
            return Ok(None);
        };
        std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| text.split_once(' '))
            .and_then(|(seq, blob)| {
                Some(Some(LastSeen {
                    seq: seq.parse().ok()?,
                    blob_id: blob.to_string(),
                }))
            })
            .ok_or(EngineError::BadState)
    }

    async fn save_seen(&self, seen: &LastSeen) -> Result<(), EngineError> {
        let text = format!("{} {}", seen.seq, seen.blob_id);
        Ok(self
            .state_store
            .put(&seen_key(self.session.vault_id), text.as_bytes())
            .await?)
    }

    /// Records `seen` when it is newer than what is stored, so an idle
    /// round writes nothing.
    async fn raise_seen(&self, seen: Option<LastSeen>) -> Result<(), EngineError> {
        let Some(seen) = seen else { return Ok(()) };
        if self.load_seen().await?.is_none_or(|old| seen.seq > old.seq) {
            self.save_seen(&seen).await?;
        }
        Ok(())
    }

    /// The pinned head must still be on the server: an edit names it as its
    /// parent.
    async fn verify_head(&mut self, head: &str) -> Result<(), EngineError> {
        let path = format!("/v1/vaults/{}/blobs/{head}", self.session.vault_id);
        match self.signed_get(&path).await {
            Err(EngineError::Client(ClientError::Rejected { code, .. })) if code == "not_found" => {
                Err(EngineError::Rollback)
            }
            other => other.map(drop),
        }
    }

    /// Asks for the one row last seen, before anything is sent again.
    async fn verify_seen(&mut self, seen: &LastSeen) -> Result<(), EngineError> {
        let path = format!(
            "/v1/vaults/{}/changes?since={}&limit=1",
            self.session.vault_id,
            seen.seq.saturating_sub(1)
        );
        let body = self.signed_get(&path).await?;
        let page: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| EngineError::BadState)?;
        let row = &page["changes"][0];
        if row["seq"].as_u64() == Some(seen.seq)
            && row["blob_id"].as_str() == Some(seen.blob_id.as_str())
        {
            Ok(())
        } else {
            Err(EngineError::Rollback)
        }
    }

    /// Whether the server has `waiting`, a manifest whose PUT was not
    /// acknowledged: the change feed is read from `cursor` to its end, and
    /// every row up to there was compared with it when it was read. `None` is
    /// not known, after any reply that is not a whole feed.
    async fn feed_has(&mut self, waiting: &str, cursor: &str) -> Option<bool> {
        let mut since = cursor.parse::<u64>().ok()?;
        loop {
            let path = format!(
                "/v1/vaults/{}/changes?since={since}&limit=500",
                self.session.vault_id
            );
            let body = self.signed_get(&path).await.ok()?;
            let page: serde_json::Value = serde_json::from_slice(&body).ok()?;
            let rows = page["changes"].as_array()?;
            if rows
                .iter()
                .any(|row| row["blob_id"].as_str() == Some(waiting))
            {
                return Some(true);
            }
            if !page["has_more"].as_bool()? {
                return Some(false);
            }
            let next = page["next_cursor"].as_str()?.parse::<u64>().ok()?;
            if next <= since {
                return None;
            }
            since = next;
        }
    }

    /// Fetches, decrypts and returns one blob's plaintext (cached per round).
    async fn fetch_blob_plain(
        &mut self,
        blob_id: BlobId,
        expected: Kind,
    ) -> Result<Vec<u8>, EngineError> {
        if let Some(bytes) = self.blob_cache.get(&blob_id) {
            return Ok(self
                .open_sealed(expected, blob_id, bytes)?
                .plaintext
                .to_vec());
        }
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        let bytes = self.signed_get(&path).await?;
        let opened = self.open_sealed(expected, blob_id, &bytes)?;
        self.blob_cache.insert(blob_id, bytes);
        Ok(opened.plaintext.to_vec())
    }

    /// Fetches a manifest entry's full plaintext, verifying size and hash.
    async fn fetch_entry_text(
        &mut self,
        path: &str,
        entry: &crate::manifest::ManifestEntry,
    ) -> Result<Vec<u8>, EngineError> {
        if entry.sz > MAX_FILE_BYTES || entry.b.len() > MAX_CHUNKS {
            return Err(EngineError::BadState);
        }
        let missing = |engine: &mut Self| {
            engine.lost.insert(path.to_string(), entry.h.clone());
            EngineError::MissingContent {
                path: path.to_string(),
            }
        };
        if self.known_missing.contains(&entry.h) {
            return Err(missing(self));
        }
        let mut plain = Vec::new();
        for (index, chunk) in entry.b.iter().enumerate() {
            let blob_id: BlobId = chunk.parse().map_err(|_| EngineError::BadState)?;
            let part = match self.fetch_blob_plain(blob_id, Kind::DataBlob).await {
                Ok(part) => part,
                Err(error) if is_unreadable(&error) => return Err(missing(self)),
                Err(error) => return Err(error),
            };
            plain.extend_from_slice(&part);
            // Streaming bound (RC7/RM5): stop fetching once the running
            // length reaches `sz` with chunks still listed, or passes
            // it — a lying entry costs its path, never the round, and
            // no allocation is sized from `sz` alone.
            if plain.len() as u64 >= entry.sz && index + 1 < entry.b.len() {
                return Err(EngineError::BadState);
            }
            if plain.len() as u64 > entry.sz {
                return Err(EngineError::BadState);
            }
        }
        if u64::try_from(plain.len()).unwrap_or(u64::MAX) != entry.sz
            || content_hash(&plain).to_string() != entry.h
        {
            return Err(EngineError::BlobHashMismatch {
                path: path.to_string(),
            });
        }
        Ok(plain)
    }

    /// Stored base text for one entry hash, verified against that hash.
    /// A mismatch is a lost base (`None`), never invented text (RC2).
    async fn base_text(&self, entry_hash: &str) -> Result<Option<Vec<u8>>, EngineError> {
        match self
            .state_store
            .get(&base_key(self.session.vault_id, entry_hash))
            .await?
        {
            Some(bytes) if content_hash(&bytes).to_string() == entry_hash => Ok(Some(bytes)),
            _ => Ok(None),
        }
    }

    /// Stores a base text inside a commit (RC2): only bytes hashing to
    /// `entry_hash` are stored, keyed by that hash; an unchanged copy is
    /// not rewritten. Callers pass bytes from a published/applied entry.
    async fn store_base_text(&self, entry_hash: &str, bytes: &[u8]) -> Result<(), EngineError> {
        if content_hash(bytes).to_string() != entry_hash {
            return Ok(());
        }
        if let Ok(Some(existing)) = self.base_text(entry_hash).await
            && existing == bytes
        {
            return Ok(());
        }
        self.state_store
            .put(&base_key(self.session.vault_id, entry_hash), bytes)
            .await?;
        Ok(())
    }

    /// Drops a base text whose entry left the base (RC2 commit cleanup).
    async fn delete_base_text(&self, entry_hash: &str) -> Result<(), EngineError> {
        self.state_store
            .delete(&base_key(self.session.vault_id, entry_hash))
            .await?;
        Ok(())
    }

    /// Drops a base text only when no remaining base entry references
    /// its hash (FM6): two paths with identical content share one
    /// record, so one path leaving the base must not delete the
    /// other's copy.
    async fn delete_base_text_unref(
        &self,
        entry_hash: &str,
        base: &BTreeMap<String, ManifestEntry>,
        except: Option<&str>,
    ) -> Result<(), EngineError> {
        if base
            .iter()
            .any(|(p, e)| Some(p.as_str()) != except && e.h == entry_hash)
        {
            return Ok(());
        }
        self.delete_base_text(entry_hash).await
    }
}

/// One locally scanned file: only its content hash is retained (RC6);
/// bytes are read on demand, one file at a time, never held whole-vault.
#[derive(Clone)]
struct LocalFile {
    hash: String,
}

/// Text loader backed by a pre-fetched map (both-changed paths only).
struct MapTextLoader {
    texts: HashMap<(Side, String), String>,
}

impl MapTextLoader {
    fn insert(&mut self, side: Side, path: &str, text: String) {
        self.texts.insert((side, path.to_string()), text);
    }
}

impl TextLoader for MapTextLoader {
    fn text(&self, side: Side, path: &str) -> Option<String> {
        self.texts.get(&(side, path.to_string())).cloned()
    }
}

/// The entry of a text merged from `sides`, not yet uploaded: the notes of both are in it.
fn placeholder_entry(text: &str, sides: [Option<&ManifestEntry>; 2]) -> ManifestEntry {
    ManifestEntry {
        b: Vec::new(),
        sz: u64::try_from(text.len()).unwrap_or(u64::MAX),
        h: content_hash(text.as_bytes()).to_string(),
        n: sides
            .into_iter()
            .flatten()
            .flat_map(|side| side.n.iter().copied())
            .collect(),
        extra: serde_json::Map::new(),
    }
}

/// A copy of a note's text is a note of its own.
fn another_note(entry: &ManifestEntry) -> ManifestEntry {
    ManifestEntry {
        n: BTreeSet::new(),
        ..entry.clone()
    }
}

/// An id is in one entry of a list. Where a merge put it in two, the entry at the path the
/// synced list has keeps it, else the first in byte order.
fn one_id_each(list: &mut BTreeMap<String, ManifestEntry>, base: &BTreeMap<String, ManifestEntry>) {
    let mut holders: BTreeMap<NoteId, Vec<&String>> = BTreeMap::new();
    for (path, entry) in list.iter() {
        for id in &entry.n {
            holders.entry(*id).or_default().push(path);
        }
    }
    let mut extra: Vec<(String, NoteId)> = Vec::new();
    for (id, paths) in holders.into_iter().filter(|(_, paths)| paths.len() > 1) {
        let synced = |path: &&&String| base.get(**path).is_some_and(|e| e.n.contains(&id));
        let kept = paths.iter().find(synced).or_else(|| paths.first()).copied();
        extra.extend(
            paths
                .into_iter()
                .filter(|path| Some(*path) != kept)
                .map(|path| (path.clone(), id)),
        );
    }
    for (path, id) in extra {
        if let Some(entry) = list.get_mut(&path) {
            entry.n.remove(&id);
        }
    }
}

/// Whether two optional remote entries are the same entry for apply
/// purposes (chunk list, size and content hash — RC3 intent matching).
fn entries_match(a: Option<&ManifestEntry>, b: Option<&ManifestEntry>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.b == y.b && x.sz == y.sz && x.h == y.h,
        _ => false,
    }
}

/// The change a resent manifest itself carries (FI4): for a delta its
/// upserts/deletes; for a snapshot, its difference from the
/// entry-merge of its parents' snapshots. Applying only this to the
/// current base never regresses pull-committed intervening changes.
fn resent_delta(
    graph: &BTreeMap<String, GraphManifest>,
    node: &GraphManifest,
) -> Result<(BTreeMap<String, ManifestEntry>, Vec<String>), EngineError> {
    if let Some(snapshot) = &node.snapshot {
        let parent_map = crate::graph::entry_merge_snapshot(graph, &node.parents)?;
        let mut upserts = BTreeMap::new();
        for (path, entry) in &snapshot.files {
            let same = parent_map.get(path).is_some_and(|old| old == entry);
            if !same {
                upserts.insert(path.clone(), entry.clone());
            }
        }
        let deletes = parent_map
            .keys()
            .filter(|path| !snapshot.files.contains_key(*path))
            .cloned()
            .collect();
        Ok((upserts, deletes))
    } else if let Some(delta) = &node.delta {
        Ok((delta.upserts.clone(), delta.deletes.clone()))
    } else {
        Ok((BTreeMap::new(), Vec::new()))
    }
}

/// Applies a resent manifest's delta to a base map (FI4), but for the names in `keep`.
fn apply_resent_delta(
    base: &mut BTreeMap<String, ManifestEntry>,
    upserts: &BTreeMap<String, ManifestEntry>,
    deletes: &[String],
    keep: &[String],
) {
    let kept = |path: &str| !keep.is_empty() && keep.contains(&names::fold(path));
    for (path, entry) in upserts {
        if !kept(path) {
            base.insert(path.clone(), entry.clone());
        }
    }
    for path in deletes {
        if !kept(path) {
            base.remove(path);
        }
    }
}

/// FM1: commit records replayed onto the base — a kill inside a 64-commit
/// batch restores each committed entry before planning, with the heads those
/// entries were folded from.
fn replay_commits(journal: &UploadJournal, state: &mut SyncState) {
    if let Some(synced) = &journal.synced {
        state.synced.clone_from(synced);
    }
    for (path, entry) in &journal.committed_bases {
        match entry {
            Some(entry) => {
                state.snapshot.insert(path.clone(), entry.clone());
            }
            None => {
                state.snapshot.remove(path);
            }
        }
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

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    fn today(&self) -> String {
        today_from_ms(self.clock.now_ms())
    }

    /// Scans synced local files, stat-skipping unchanged ones by the
    /// recorded (size, `modified_ms`) index. Bytes are read only for files
    /// whose stat changed.
    async fn scan_local(
        &mut self,
        index: &BTreeMap<String, LocalIndex>,
        last_scan_ms: i64,
    ) -> Result<
        (
            BTreeMap<String, LocalFile>,
            BTreeMap<String, LocalIndex>,
            i64,
        ),
        EngineError,
    > {
        let started_ms = self.clock.now_ms();
        let mut files = BTreeMap::new();
        let mut new_index = BTreeMap::new();
        for path in self.vault.list("").await? {
            let text = path.as_str().to_string();
            if !is_synced(&text) {
                continue;
            }
            let meta = match self.vault.stat(&path).await {
                Ok(meta) => meta,
                Err(PortError::NotFound(_)) => continue,
                Err(e) => return Err(e.into()),
            };
            let indexed = index.get(&text);
            // Stat-skip only with a safely-old mtime: a file modified
            // within the filesystem granularity of the last scan is
            // always rehashed (racy timestamps, §7.4 revision).
            let hash = match indexed {
                Some(ix)
                    if ix.size == meta.len
                        && ix.modified_ms == meta.modified_ms
                        && meta.modified_ms < last_scan_ms - 2000 =>
                {
                    ix.hash.clone()
                }
                _ => {
                    self.scan_rehashed = true;
                    match self.vault.read(&path).await {
                        // Read only to hash; the bytes are dropped at once
                        // (RC6: the scan never retains file contents). A
                        // file removed between listing and read is absent.
                        Ok(bytes) => content_hash(&bytes).to_string(),
                        Err(PortError::NotFound(_)) => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
            };
            new_index.insert(
                text.clone(),
                LocalIndex {
                    hash: hash.clone(),
                    size: meta.len,
                    modified_ms: meta.modified_ms,
                },
            );
            files.insert(text, LocalFile { hash });
        }
        Ok((files, new_index, started_ms))
    }

    /// Reads one local file's bytes on demand (RC6: one file at a time,
    /// never from a retained scan copy).
    async fn local_bytes(&self, path: &str) -> Result<Vec<u8>, EngineError> {
        let vault_path = VaultPath::new(path).map_err(|_| EngineError::BadState)?;
        Ok(self.vault.read(&vault_path).await?)
    }

    /// Opens an envelope with the key of the epoch its header names.
    fn open_sealed(
        &self,
        expected: Kind,
        blob_id: BlobId,
        sealed: &[u8],
    ) -> Result<OpenedEnvelope, EngineError> {
        let key = self.session.key_for(parse_header(sealed)?.epoch)?;
        Ok(delu_crypt::open(
            key.as_bytes(),
            expected,
            self.session.vault_id,
            blob_id,
            sealed,
        )?)
    }

    /// Decodes one sealed manifest envelope from the feed.
    fn decode_manifest(
        &self,
        blob_id: BlobId,
        sealed: &[u8],
    ) -> Result<GraphManifest, EngineError> {
        // Checked when it arrived ([`Self::check_arrived`]).
        let signed = match split_change(sealed) {
            Ok(signed) => signed,
            Err(error @ delu_crypt::Error::UnknownVersion(_)) => return Err(error.into()),
            Err(_) => return Err(delu_crypt::Error::BadSignature.into()),
        };
        // What it is, as its header says: the seal binds that, so nothing
        // else opens.
        let header = parse_header(signed.envelope)?;
        let expected = [Kind::SnapshotManifest, Kind::RootManifest]
            .into_iter()
            .find(|kind| kind.byte() == header.kind_byte)
            .unwrap_or(Kind::Manifest);
        let epoch = header.epoch;
        let opened = self.open_sealed(expected, blob_id, signed.envelope)?;
        let node = if expected == Kind::Manifest {
            GraphManifest::from_delta(DeltaManifest::decode(&opened.plaintext)?)
        } else {
            GraphManifest::from_snapshot(SnapshotManifest::decode(&opened.plaintext)?)
        };
        Ok(node.signed(device_fingerprint(&signed.signer), signed.hash, epoch))
    }

    /// Checks the signature on manifest bytes as the server hands them over,
    /// before they are read or kept. `false` for bytes from a newer version,
    /// which nothing here can check: reading them stops the round, and they
    /// are not kept, as what is kept is not checked again.
    fn check_arrived(&self, blob_id: BlobId, bytes: &[u8]) -> Result<bool, EngineError> {
        match verify_change(bytes, self.session.vault_id, blob_id) {
            Ok(_) => Ok(true),
            Err(delu_crypt::Error::UnknownVersion(_)) => Ok(false),
            Err(_) => Err(delu_crypt::Error::BadSignature.into()),
        }
    }

    async fn ensure_sealed(&mut self, blob_id: BlobId) -> Result<Vec<u8>, EngineError> {
        let key = sealed_key(self.session.vault_id, &blob_id.to_string());
        if let Some(bytes) = self.state_store.get(&key).await? {
            return Ok(bytes);
        }
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
        let bytes = self.signed_get(&path).await?;
        if self.check_arrived(blob_id, &bytes)? {
            self.state_store.put(&key, &bytes).await?;
        }
        Ok(bytes)
    }

    /// Decodes a sealed manifest, refetching by id when the stored bytes
    /// no longer decode (RC1/RM12). Unknown-version errors are returned
    /// as-is for the caller's stopped-round handling; a 404 on the
    /// refetch surfaces as the client's rejection.
    async fn decode_manifest_refetch(
        &mut self,
        blob_id: BlobId,
        sealed: &[u8],
    ) -> Result<GraphManifest, EngineError> {
        match self.decode_manifest(blob_id, sealed) {
            Ok(node) => Ok(node),
            Err(
                e @ (EngineError::Manifest(ManifestError::UnknownVersion(_))
                | EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))),
            ) => Err(e),
            Err(_) => {
                let key = sealed_key(self.session.vault_id, &blob_id.to_string());
                self.state_store.delete(&key).await?;
                let path = format!("/v1/vaults/{}/blobs/{blob_id}", self.session.vault_id);
                let fresh = self.signed_get(&path).await?;
                if self.check_arrived(blob_id, &fresh)? {
                    self.state_store.put(&key, &fresh).await?;
                }
                self.decode_manifest(blob_id, &fresh)
            }
        }
    }
}

/// Ids one batched read asks for. The server takes 256, but a reply is held
/// whole: 64 manifests leave a first sync's peak memory where it was, 128
/// add over a MiB to it.
const BLOBS_PER_READ: usize = 64;

/// Whether a feed row of this kind is a manifest: a delta, a snapshot or a
/// root.
fn is_manifest_row(kind: u64) -> bool {
    [Kind::Manifest, Kind::SnapshotManifest, Kind::RootManifest]
        .iter()
        .any(|manifest| u64::from(manifest.byte()) == kind)
}

/// The blob a feed row names, if it is a manifest.
fn manifest_id(row: &serde_json::Value) -> Option<BlobId> {
    row["kind"]
        .as_u64()
        .is_some_and(is_manifest_row)
        .then(|| row["blob_id"].as_str()?.parse().ok())
        .flatten()
}

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// Loads known manifests from the sealed store, refetching any whose
    /// sealed bytes went missing by id. Returns false when a gap cannot be
    /// refilled (caller resets the cursor and refolds from the feed).
    async fn load_graph(
        &mut self,
        state: &SyncState,
    ) -> Result<Option<BTreeMap<String, GraphManifest>>, EngineError> {
        // A device just paired holds only the newest key. One added again
        // still has manifests sealed under older ones: fetch the chain first.
        if !state.manifest_ids.is_empty()
            && self.session.links.len() + 1 < usize::from(self.session.epoch)
        {
            self.catch_up("0", &state.roster).await?;
        }
        let mut graph: BTreeMap<String, GraphManifest> = BTreeMap::new();
        for id in &state.manifest_ids {
            let blob_id: BlobId = id.parse().map_err(|_| EngineError::BadState)?;
            let bytes = match self.ensure_sealed(blob_id).await {
                Ok(bytes) => bytes,
                Err(e) if is_unreadable(&e) => return Ok(None),
                Err(e) => return Err(e),
            };
            match self.decode_manifest_refetch(blob_id, &bytes).await {
                Ok(node) => {
                    graph.insert(id.clone(), node);
                }
                Err(
                    EngineError::Manifest(ManifestError::UnknownVersion(_))
                    | EngineError::Crypto(delu_crypt::Error::UnknownVersion(_)),
                ) => {
                    // A stored manifest from a newer client: keep it out of
                    // the graph (push stays stopped via the feed pass below
                    // only if it is also ahead in the feed; locally it is
                    // simply not folded).
                }
                Err(e) if is_unreadable(&e) => {
                    // No copy that reads: a gap the caller refills from
                    // `since=0`.
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(Some(graph))
    }

    /// Fetches absent manifests by id into `graph` and the persisted
    /// manifest list (prune design A, P4): the sealed store is a cache,
    /// the server log is the truth. Progress is saved once per batch so
    /// an aborted round resumes. A 404 is the gap rule's signal.
    async fn refetch_manifests(
        &mut self,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
        ids: &[String],
    ) -> Result<RefetchOutcome, EngineError> {
        let mut fetched = 0usize;
        for id in ids {
            if graph.contains_key(id) {
                continue;
            }
            let gap = || Ok(RefetchOutcome::Gap(Some(id.clone())));
            let Ok(blob_id) = id.parse::<BlobId>() else {
                return gap();
            };
            // No state saves here (I3): callers persist once per round
            // (or per batch at loop exit), never per fetched manifest.
            let sealed = match self.ensure_sealed(blob_id).await {
                Ok(bytes) => bytes,
                Err(error) if is_unreadable(&error) => return gap(),
                Err(error) => return Err(error),
            };
            // Undecodable bytes (kept or just fetched) are fetched once more
            // and never left in the store to fail every later round (m1).
            match self.decode_manifest_refetch(blob_id, &sealed).await {
                Ok(node) => graph.insert(id.clone(), node),
                Err(error) if is_unreadable(&error) => {
                    self.forget_copies(std::slice::from_ref(id)).await?;
                    return gap();
                }
                Err(error) => return Err(error),
            };
            if !state.manifest_ids.contains(id) {
                state.manifest_ids.push(id.clone());
            }
            fetched += 1;
        }
        Ok(RefetchOutcome::Fetched(fetched))
    }

    /// Reads one change from the feed into `graph`. One that cannot be read is
    /// left out and noted in `state.skipped`.
    async fn take_change(
        &mut self,
        id: &str,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
        passed_over: &PassedOver,
    ) -> Result<Took, EngineError> {
        let blob_id: BlobId = id.parse().map_err(|_| EngineError::BadState)?;
        let sealed = match self.ensure_sealed(blob_id).await {
            Ok(sealed) => sealed,
            Err(error) if is_unreadable(&error) => {
                state.skipped.insert(id.to_string());
                return Ok(Took::Done);
            }
            Err(error) => return Err(error),
        };
        // Sealed with a key from before the last removal: no device applies
        // it, whoever sends it and whenever.
        if self.is_behind(&sealed) {
            return Ok(Took::Behind);
        }
        match self.decode_manifest_refetch(blob_id, &sealed).await {
            Ok(node) => {
                graph.insert(id.to_string(), node);
                if !state.manifest_ids.iter().any(|kept| kept == id) {
                    state.manifest_ids.push(id.to_string());
                }
            }
            Err(
                EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))
                | EngineError::Manifest(ManifestError::UnknownVersion(_)),
            ) => {
                if !self.passes_over(blob_id, &sealed, passed_over) {
                    return Ok(Took::Newer);
                }
            }
            Err(error) if is_unreadable(&error) => {
                self.forget_copies(&[id.to_string()]).await?;
                state.skipped.insert(id.to_string());
            }
            Err(error) => return Err(error),
        }
        Ok(Took::Done)
    }

    /// What this device knows about who may have written what: a change left
    /// out is looked at again when this differs.
    fn known_now(&self, state: &SyncState) -> String {
        let devices: BTreeSet<&str> = state
            .roster
            .iter()
            .chain(&self.session.roster)
            .map(|entry| entry.fingerprint.as_str())
            .collect();
        format!(
            "{} {} {}",
            self.session.epoch,
            self.session.record.as_deref().unwrap_or_default(),
            devices.into_iter().collect::<Vec<_>>().join(",")
        )
    }

    /// Folds `graph`, fetching what it lacks. A change the server cannot give
    /// is left out with all that is built on it.
    async fn fold_settled(
        &mut self,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
    ) -> Result<FoldedGraph, EngineError> {
        loop {
            match fold(graph) {
                Ok(folded) => return Ok(folded),
                Err(
                    error @ (crate::graph::GraphError::MissingParent(_)
                    | crate::graph::GraphError::NeedsRefetch(_)),
                ) => match self.refetch_for_error("fold", state, graph, error).await? {
                    RefetchOutcome::Gap(Some(id)) => leave_out(id, state, graph),
                    RefetchOutcome::Gap(None) | RefetchOutcome::Fetched(0) => {
                        return Err(EngineError::BadState);
                    }
                    RefetchOutcome::Fetched(_) => {}
                },
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Routes a fold-computation error to its refetch (design A, P4).
    async fn refetch_for_error(
        &mut self,
        _site: &str,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
        error: crate::graph::GraphError,
    ) -> Result<RefetchOutcome, EngineError> {
        match error {
            crate::graph::GraphError::MissingParent(id) => {
                self.refetch_manifests(state, graph, std::slice::from_ref(&id))
                    .await
            }
            crate::graph::GraphError::NeedsRefetch(ids) => {
                self.refetch_manifests(state, graph, &ids).await
            }
            other => Err(other.into()),
        }
    }

    /// Pulls the change feed from `cursor`, fetching new manifest blobs.
    /// With `seen`, the same request starts one row early and the read
    /// fails with [`EngineError::Rollback`] unless the server still shows
    /// that blob under that number, so the check costs no request.
    // Reason: one feed walk; the history check has to sit inside it.
    #[allow(clippy::too_many_lines)]
    async fn pull_feed(
        &mut self,
        state: &mut SyncState,
        cursor: &str,
        sealed_pending: Option<&str>,
        seen: Option<&LastSeen>,
        passed_over: &PassedOver,
    ) -> Result<Pulled, EngineError> {
        let (mut graph, reset) = match self.load_graph(state).await? {
            Some(graph) => (graph, false),
            None => (BTreeMap::new(), true),
        };
        if reset {
            state.manifest_ids.clear();
        }
        let start_cursor = if reset {
            "0".to_string()
        } else {
            cursor.to_string()
        };
        let left_before = state.skipped.clone();
        // The whole feed is read: what is not in it, or on the server by id,
        // is not there.
        let whole = start_cursor == "0";
        // Left out before this read.
        let earlier: Vec<String> = state.skipped.iter().cloned().collect();
        let mut good_cursor = start_cursor.clone();
        let mut stopped = false;
        let mut sealed_acked = false;
        let mut pulled = 0usize;
        // Rows up to the cursor are folded already.
        let folded_through = start_cursor.parse::<u64>().unwrap_or(0);
        // With no row saved yet, the one at the cursor is read again to keep.
        let again = seen.map_or(folded_through, |seen| seen.seq);
        let mut next_cursor = if again.saturating_sub(1) < folded_through {
            again.saturating_sub(1).to_string()
        } else {
            start_cursor
        };
        let mut unverified = seen;
        let mut last = None;
        let mut behind = Vec::new();
        let (mut taken, mut retried) = (Vec::new(), Vec::new());
        // Feed guard (RC7/RM11): a page whose next_cursor revisits any
        // cursor already seen this round (including a two-cycle) fails
        // the round promptly instead of holding it open.
        let mut seen_cursors: BTreeSet<String> = BTreeSet::new();
        'pages: loop {
            let requested = next_cursor.clone();
            seen_cursors.insert(requested.clone());
            let path = format!(
                "/v1/vaults/{}/changes?since={requested}&limit=500",
                self.session.vault_id
            );
            let body = self.signed_get(&path).await?;
            let page: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| EngineError::BadState)?;
            let changes = page["changes"].as_array().ok_or(EngineError::BadState)?;
            if changes.len() > 500 {
                return Err(EngineError::BadState);
            }
            let page_next = page["next_cursor"]
                .as_str()
                .ok_or(EngineError::BadState)?
                .to_string();
            let has_more = page["has_more"].as_bool() == Some(true);
            if has_more && (changes.is_empty() || seen_cursors.contains(&page_next)) {
                return Err(EngineError::BadState);
            }
            // The key changed, or the server went back: follow it before
            // opening this page's rows.
            let epoch = page["epoch"]
                .as_u64()
                .ok_or(EngineError::Client(ClientError::OldServer))?;
            if epoch != u64::from(self.session.epoch)
                || page["record"].as_str() != self.session.record.as_deref()
            {
                // A server that went back is told as that before its key is
                // judged: what would check the key may be behind the cursor.
                if let Some(seen) = unverified {
                    self.verify_seen(seen).await?;
                }
                self.catch_up(&folded_through.to_string(), &state.roster)
                    .await?;
            }
            let lacking: Vec<BlobId> = changes
                .iter()
                .filter(|change| change["seq"].as_u64().is_some_and(|s| s > folded_through))
                .filter_map(manifest_id)
                .filter(|id| !graph.contains_key(&id.to_string()))
                .collect();
            self.fetch_manifests(&lacking).await?;
            for change in changes {
                let seq = change["seq"].as_u64().ok_or(EngineError::BadState)?;
                let kind_byte = change["kind"].as_u64().unwrap_or(0);
                let blob_text = change["blob_id"]
                    .as_str()
                    .ok_or(EngineError::BadState)?
                    .to_string();
                if let Some(seen) = unverified
                    && seq >= seen.seq
                {
                    if seq != seen.seq || blob_text != seen.blob_id {
                        return Err(EngineError::Rollback);
                    }
                    unverified = None;
                }
                last = Some(LastSeen {
                    seq,
                    blob_id: blob_text.clone(),
                });
                if seq <= folded_through {
                    continue;
                }
                pulled += 1;
                if sealed_pending == Some(blob_text.as_str()) {
                    sealed_acked = true;
                }
                if is_manifest_row(kind_byte) {
                    if !graph.contains_key(&blob_text) {
                        match self
                            .take_change(&blob_text, state, &mut graph, passed_over)
                            .await?
                        {
                            Took::Done => taken.push(blob_text.clone()),
                            Took::Behind => behind.push(blob_text.clone()),
                            Took::Newer => {
                                stopped = true;
                                break 'pages;
                            }
                        }
                    }
                } else if kind_byte != 1 {
                    stopped = true;
                    break 'pages;
                }
                good_cursor = seq.to_string();
            }
            if stopped {
                break;
            }
            good_cursor.clone_from(&page_next);
            next_cursor = page_next;
            if !has_more {
                break;
            }
        }
        // A read cut short by a newer version sends nothing, so it need
        // not have reached the row.
        if !stopped && unverified.is_some() {
            return Err(EngineError::Rollback);
        }
        // What was left out is looked at again when something new arrived, or
        // the devices or keys changed. An idle round asks for nothing.
        let now = self.known_now(state);
        let again = pulled > 0 || now != state.skipped_at;
        state.skipped_at = now;
        if again {
            for id in earlier {
                state.skipped.remove(&id);
                if graph.contains_key(&id) {
                    continue;
                }
                match self
                    .take_change(&id, state, &mut graph, passed_over)
                    .await?
                {
                    Took::Done => retried.push(id),
                    Took::Behind => behind.push(id),
                    Took::Newer => {
                        state.skipped.insert(id);
                    }
                }
            }
        }
        let new_history = self.start_history(state, &mut graph, &mut behind).await?;
        // After the whole feed, a change on top of one that is nowhere cannot
        // be folded. Before that, the fold asks for it.
        if whole {
            loop {
                let absent = graph
                    .values()
                    .filter(|node| node.snapshot.is_none())
                    .flat_map(|node| &node.parents)
                    .find(|parent| !graph.contains_key(*parent) && !state.skipped.contains(*parent))
                    .cloned();
                let Some(id) = absent else { break };
                if let RefetchOutcome::Gap(Some(id)) =
                    self.refetch_manifests(state, &mut graph, &[id]).await?
                {
                    state.skipped.insert(id);
                }
            }
        }
        drop_unfoldable(&mut graph, &mut state.skipped, whole);
        state.manifest_ids.retain(|id| !state.skipped.contains(id));
        state.unread |= state.skipped.iter().any(|id| !left_before.contains(id));
        // What was read again is older than what is new, so it counts first.
        self.count_theirs(state, &graph, retried.iter().chain(&taken));
        Ok(Pulled {
            again,
            graph,
            cursor: good_cursor,
            stopped,
            new_rows: pulled,
            sealed_acked,
            last,
            new_history,
            behind,
        })
    }

    /// Counts, in the order given, what was read and what was left out of the
    /// other devices' changes (see [`RoundReport::nothing_read`]).
    fn count_theirs<'a>(
        &self,
        state: &mut SyncState,
        graph: &BTreeMap<String, GraphManifest>,
        ids: impl Iterator<Item = &'a String>,
    ) {
        let own = self.session.identity.fingerprint();
        for id in ids {
            match graph.get(id) {
                Some(node) if node.signer != own => {
                    state.unread_in_a_row = 0;
                    state.read_theirs = true;
                }
                None if state.skipped.contains(id) => {
                    state.unread_in_a_row = state.unread_in_a_row.saturating_add(1);
                }
                _ => {}
            }
        }
    }

    /// Drops the kept copies of these manifests.
    async fn forget_copies(&self, ids: &[String]) -> Result<(), EngineError> {
        for id in ids {
            self.state_store
                .delete(&sealed_key(self.session.vault_id, id))
                .await?;
        }
        Ok(())
    }

    /// Whether these bytes were sealed with a key older than the one the
    /// history starts under.
    fn is_behind(&self, sealed: &[u8]) -> bool {
        self.session.trust.history.is_some_and(|start| {
            parse_header(sealed).is_ok_and(|header| header.epoch < start.epoch)
        })
    }

    /// Whether a manifest this build cannot read is one a read goes past, by
    /// who can be told to have signed it.
    fn passes_over(&self, blob_id: BlobId, sealed: &[u8], passed_over: &PassedOver) -> bool {
        let signer = verify_change(sealed, self.session.vault_id, blob_id)
            .map(|change| device_fingerprint(&change.signer));
        match passed_over {
            PassedOver::These(devices) => signer.is_ok_and(|by| devices.contains(&by)),
            PassedOver::AllBut(devices) => !signer.is_ok_and(|by| devices.contains(&by)),
        }
    }

    /// Whose change from a newer version does not stop a read: nobody's,
    /// unless a Recover's key change waits, and then only a kept device's
    /// counts.
    fn passed_over(&self) -> PassedOver {
        match &self.session.recover {
            Some(choice) => PassedOver::AllBut(
                choice
                    .stays
                    .iter()
                    .filter_map(entry_fingerprint)
                    .map(|(fingerprint, _)| fingerprint)
                    .collect(),
            ),
            None => PassedOver::These(BTreeSet::new()),
        }
    }

    /// Cuts `graph` down to the history of the newest key: nothing sealed with
    /// an older one, and the root as its first manifest (§7.2). Returns the
    /// root as it was written, parents and all, when `state` is still on an
    /// older history, for the caller to switch.
    async fn start_history(
        &mut self,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
        behind: &mut Vec<String>,
    ) -> Result<Option<GraphManifest>, EngineError> {
        let Some(start) = self.session.trust.history else {
            return Ok(None);
        };
        let older: Vec<String> = graph
            .iter()
            .filter(|(_, node)| node.epoch < start.epoch)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &older {
            graph.remove(id);
        }
        state.manifest_ids.retain(|id| !older.contains(id));
        behind.extend(older);
        let switching = state.history < start.epoch;
        let id = start.root.blob_id.to_string();
        if switching && !graph.contains_key(&id) {
            let sealed = self
                .ensure_sealed(start.root.blob_id)
                .await
                .map_err(refused_root)?;
            let node = self
                .decode_manifest_refetch(start.root.blob_id, &sealed)
                .await
                .map_err(refused_root)?;
            graph.insert(id.clone(), node);
            state.manifest_ids.push(id.clone());
        }
        // Behind a later summary the root may have been trimmed.
        let Some(root) = graph.get_mut(&id) else {
            return Ok(None);
        };
        // Signed by the device that made the removal, and the bytes its record
        // names: nothing else starts a history.
        if !start.names(root) {
            let key = sealed_key(self.session.vault_id, &id);
            self.state_store.delete(&key).await?;
            return Err(EngineError::RootRefused);
        }
        let written = switching.then(|| root.clone());
        root.parents.clear();
        Ok(written)
    }

    /// Whether the file at `path` here is not the one `files` has.
    async fn differs_here(
        &self,
        path: &str,
        files: Option<&BTreeMap<String, ManifestEntry>>,
    ) -> Result<bool, EngineError> {
        let there = files
            .and_then(|files| files.get(path))
            .map(|entry| &entry.h);
        let here = match self.local_bytes(path).await {
            Ok(bytes) => Some(content_hash(&bytes).to_string()),
            Err(EngineError::Port(PortError::NotFound(_))) => None,
            Err(error) => return Err(error),
        };
        Ok(here.as_ref() != there)
    }

    /// Moves this device to the history of the newest key. A copy the new one
    /// has not seen stops being a base for every file that differs in it, so
    /// those are treated as when joining: both kept, nothing deleted. What
    /// this device had written under a removed device's change is put back
    /// first (§7.2). `older` is what was read of the old history.
    async fn switch_history(
        &mut self,
        state: &mut SyncState,
        graph: &BTreeMap<String, GraphManifest>,
        older: &[String],
        root: &GraphManifest,
    ) -> Result<(), EngineError> {
        let Some(start) = self.session.trust.history else {
            return Ok(());
        };
        if let Some(reached) = self
            .unseen_by(root, &state.synced, &state.snapshot, graph)
            .await?
        {
            let unseen = self.held_unseen(&state.synced, &reached).await?;
            state.came_back |= self.put_back_own_words(root, &unseen).await?;
            let files = root.snapshot.as_ref().map(|snapshot| &snapshot.files);
            for (path, hash) in own_words::drop_unseen_base(&mut state.snapshot, files) {
                // A file that now differs from the new history is kept beside
                // its copy there, or comes back to it.
                state.came_back |= self.differs_here(&path, files).await?;
                self.delete_base_text_unref(&hash, &state.snapshot, None)
                    .await?;
            }
        }
        state.missing.clear();
        // What could not be read of the old history is gone with it.
        state.unread_in_a_row = 0;
        state.manifest_ids.retain(|id| graph.contains_key(id));
        state.history = start.epoch;
        // A pin of the new history stays, also one newer than the root: a
        // server that does not show it has gone back (sync-clearing.md §5).
        if state.head.as_ref().is_none_or(|pin| older.contains(pin)) {
            state.head = Some(start.root.blob_id.to_string());
        }
        state.since_snapshot = 0;
        self.save_state(state).await
    }

    /// Merges divergent heads at entry level, resolving content conflicts
    /// through the planner. Returns (merged files, merged texts for
    /// placeholders, conflicts found).
    async fn resolve_remote(
        &mut self,
        state: &mut SyncState,
        graph: &mut BTreeMap<String, GraphManifest>,
        folded: &FoldedGraph,
    ) -> Result<ResolvedRemote, EngineError> {
        // Refetch loop (design A, P4): an absent or unsettled ancestor
        // fetched by id recomputes the whole resolution; fetched ids
        // persist once at loop exit (I3 batched saves).
        let mut fetched_total = 0usize;
        loop {
            match self.resolve_remote_once(graph, folded).await {
                Ok(remote) => {
                    if fetched_total > 0 {
                        self.save_state(state).await?;
                    }
                    return Ok(remote);
                }
                Err(EngineError::Graph(
                    error @ (crate::graph::GraphError::MissingParent(_)
                    | crate::graph::GraphError::NeedsRefetch(_)),
                )) => match self
                    .refetch_for_error("resolve", state, graph, error)
                    .await?
                {
                    // m4: the fold site above already settled this same
                    // head ancestry this round, so a Gap here should be
                    // unreachable; BadState surfaces it (progress saved)
                    // instead of the fold site's cursor reset.
                    RefetchOutcome::Fetched(0) | RefetchOutcome::Gap(_) => {
                        if fetched_total > 0 {
                            self.save_state(state).await?;
                        }
                        return Err(EngineError::BadState);
                    }
                    RefetchOutcome::Fetched(n) => fetched_total += n,
                },
                Err(error) => return Err(error),
            }
        }
    }

    async fn resolve_remote_once(
        &mut self,
        graph: &BTreeMap<String, GraphManifest>,
        folded: &FoldedGraph,
    ) -> Result<ResolvedRemote, EngineError> {
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        let mut conflicts: Vec<ConflictRecord> = Vec::new();
        let mut clashes: Vec<ClashRecord> = Vec::new();
        let mut their_sides: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut left_out = folded.left_out.clone();
        if folded.heads.len() <= 1 {
            return Ok(ResolvedRemote {
                left_out,
                files: folded.files.clone(),
                roster: folded.roster.clone(),
                texts,
                conflicts,
                clashes,
                their_sides,
            });
        }
        let ancestor = crate::graph::common_ancestor(graph, &folded.heads);
        let base_files = match &ancestor {
            Some(id) => snapshot_at(graph, id)?,
            None => BTreeMap::new(),
        };
        let mut acc = snapshot_at(graph, &folded.heads[0])?;
        // `acc` holds heads[0]'s content, so every fold merge names it by that
        // head's device — never by this device's name (H1).
        let acc_device = graph
            .get(&folded.heads[0])
            .and_then(|node| {
                node.snapshot
                    .as_ref()
                    .map(|s| s.device_name.clone())
                    .or_else(|| node.delta.as_ref().map(|d| d.device_name.clone()))
            })
            .filter(|name| !name.is_empty())
            .or_else(|| Some(folded.heads[0].clone()))
            .unwrap_or_default();
        for (before, head) in folded.heads.iter().enumerate().skip(1) {
            let mut head_files = snapshot_at(graph, head)?;
            // One name is one name before the entries are matched by path.
            let (settled, base) = settle_heads(&base_files, &mut acc, &mut head_files);
            texts.retain(|path, _| !settled.ours_gone.contains(path));
            left_out.retain(|path, _| !settled.base_gone.contains(path));
            names::respell(&mut texts, &settled.ours);
            for moves in [&settled.base, &settled.theirs] {
                names::respell(&mut left_out, moves);
            }
            let merged = merge_head_entries(&base, &acc, &head_files);
            acc = merged.files.clone();
            let their_device = graph
                .get(head)
                .and_then(|node| {
                    node.snapshot
                        .as_ref()
                        .map(|s| s.device_name.clone())
                        .or_else(|| node.delta.as_ref().map(|d| d.device_name.clone()))
                })
                .filter(|name| !name.is_empty())
                .or_else(|| Some(head.clone()))
                .unwrap_or_default();
            let their_date = today_from_ms(graph.get(head).map_or(0, |node| node.at));
            for path in &merged.conflicts {
                self.resolve_entry_conflict(
                    graph,
                    (&folded.heads[..before], head),
                    &settled,
                    &mut left_out,
                    &base,
                    &head_files,
                    path,
                    &acc_device,
                    &their_device,
                    &their_date,
                    &mut acc,
                    &mut texts,
                    &mut conflicts,
                    &mut clashes,
                    &mut their_sides,
                )
                .await?;
            }
        }
        Ok(ResolvedRemote {
            left_out,
            files: acc,
            roster: folded.roster.clone(),
            texts,
            conflicts,
            clashes,
            their_sides,
        })
    }

    /// Content-resolves one entry-level head conflict in `acc` via the planner.
    /// Where both sides have the file and one cannot be read, the other is
    /// taken as it is and the versions of the unread side are named (§7.2).
    // Reason: one conflict, then what each plan does to the merged entries.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn resolve_entry_conflict(
        &mut self,
        graph: &BTreeMap<String, GraphManifest>,
        (our_heads, their_head): (&[String], &String),
        settled: &names::Settled,
        left_out: &mut LeftOut,
        base_files: &BTreeMap<String, crate::manifest::ManifestEntry>,
        head_files: &BTreeMap<String, crate::manifest::ManifestEntry>,
        path: &str,
        our_device: &str,
        their_device: &str,
        their_date: &str,
        acc: &mut BTreeMap<String, crate::manifest::ManifestEntry>,
        texts: &mut BTreeMap<String, String>,
        conflicts: &mut Vec<ConflictRecord>,
        clashes: &mut Vec<ClashRecord>,
        their_sides: &mut BTreeMap<String, (String, String)>,
    ) -> Result<(), EngineError> {
        let base_entry = base_files.get(path).cloned();
        let ours_entry = acc.get(path).cloned();
        let theirs_entry = head_files.get(path).cloned();
        let mut loader = MapTextLoader {
            texts: HashMap::new(),
        };
        let (mut ours_unread, mut theirs_unread) = (false, false);
        for (side, entry) in [
            (Side::Base, &base_entry),
            (Side::Ours, &ours_entry),
            (Side::Theirs, &theirs_entry),
        ] {
            // What an earlier pair of heads merged to is here, not on the
            // server.
            if side == Side::Ours
                && let Some(text) = texts.get(path)
            {
                loader.insert(side, path, text.clone());
            } else if let Some(entry) = entry {
                // A failed fetch while resolving heads aborts the round
                // before any write (RC7/RM9) — never silently degraded
                // to keep-both. A bad size/hash costs the path later at
                // apply time, so those stay missing-text here.
                match self.fetch_entry_text(path, entry).await {
                    Ok(bytes) => {
                        if let Some(text) = planner_text(path, bytes) {
                            loader.insert(side, path, text);
                        }
                    }
                    Err(
                        EngineError::BadState
                        | EngineError::BlobHashMismatch { .. }
                        | EngineError::MissingContent { .. },
                    ) => {
                        ours_unread |= side == Side::Ours;
                        theirs_unread |= side == Side::Theirs;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if ours_entry.is_some() && theirs_entry.is_some() && (ours_unread || theirs_unread) {
            // One side read is taken as it is; with neither, the first stays.
            let lost = if theirs_unread {
                std::slice::from_ref(their_head)
            } else {
                if let Some(entry) = theirs_entry {
                    acc.insert(path.to_string(), entry);
                }
                texts.remove(path);
                our_heads
            };
            // The graph is whole down to the common ancestor, so the flag is
            // not asked.
            let kept = base_entry.as_ref().map(|e| e.h.as_str());
            // The unread side knows the file by its own spelling.
            let moves = if theirs_unread {
                &settled.theirs
            } else {
                &settled.ours
            };
            let was = names::spelled_before(moves, path);
            let (lost_names, _) = versions_since(graph, lost, was, kept);
            if !lost_names.is_empty() {
                left_out
                    .entry(path.to_string())
                    .or_default()
                    .extend(lost_names);
            }
            return Ok(());
        }
        let state1 = |entry: &Option<crate::manifest::ManifestEntry>| -> FileStates {
            match entry {
                Some(e) => BTreeMap::from([(path.to_string(), FileState::new(e.h.clone()))]),
                None => BTreeMap::new(),
            }
        };
        let plans = plan_some_paths(
            &state1(&base_entry),
            &state1(&ours_entry),
            &state1(&theirs_entry),
            &PlannerNames {
                our_device,
                their_device,
                date: their_date,
            },
            &loader,
            &|name| acc.contains_key(name) || head_files.contains_key(name),
        )?;
        for plan in plans {
            let copy_path = match &plan.action {
                PlannedAction::ConflictCopy { copy_path, .. }
                | PlannedAction::SetAside { copy_path } => Some(copy_path.clone()),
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
                PlannedAction::TakeTheirs => {
                    // What earlier heads merged to is no longer the note.
                    texts.remove(path);
                    match &theirs_entry {
                        Some(entry) => {
                            acc.insert(path.to_string(), entry.clone());
                        }
                        None => {
                            acc.remove(path);
                        }
                    }
                }
                PlannedAction::Merged(text) => {
                    record_spans(clashes, path, &plan.clash_spans);
                    if !plan.clash_spans.is_empty()
                        && let Some(theirs) = loader.texts.get(&(Side::Theirs, path.to_string()))
                    {
                        their_sides
                            .insert(path.to_string(), (their_device.to_string(), theirs.clone()));
                    }
                    let sides = [ours_entry.as_ref(), theirs_entry.as_ref()];
                    acc.insert(path.to_string(), placeholder_entry(&text, sides));
                    texts.insert(path.to_string(), text);
                }
                PlannedAction::ConflictCopy {
                    merged_text: Some(text),
                    copy_path,
                } => {
                    let sides = [ours_entry.as_ref(), theirs_entry.as_ref()];
                    acc.insert(path.to_string(), placeholder_entry(&text, sides));
                    texts.insert(path.to_string(), text);
                    if let Some(entry) = &theirs_entry {
                        acc.insert(copy_path, another_note(entry));
                    }
                }
                PlannedAction::ConflictCopy {
                    merged_text: None,
                    copy_path,
                } => {
                    if let Some(entry) = &theirs_entry {
                        acc.insert(copy_path, another_note(entry));
                    }
                }
                PlannedAction::SetAside { copy_path } => {
                    // What earlier heads merged to goes with its entry.
                    if let Some(text) = texts.remove(path) {
                        texts.insert(copy_path.clone(), text);
                    }
                    if let Some(entry) = &ours_entry {
                        acc.insert(copy_path, another_note(entry));
                    }
                    if let Some(entry) = &theirs_entry {
                        acc.insert(path.to_string(), entry.clone());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// A list as [`names::settle`] takes it.
fn listed(list: &BTreeMap<String, ManifestEntry>) -> names::Files<'_> {
    list.iter()
        .map(|(path, entry)| {
            let file = names::File {
                hash: &entry.h,
                ids: &entry.n,
            };
            (path.as_str(), file)
        })
        .collect()
}

/// The files here as [`names::settle`] takes them, with the ids of the note each one is.
fn listed_here<'a>(
    local: &'a BTreeMap<String, LocalFile>,
    mine: &'a BTreeMap<String, BTreeSet<NoteId>>,
) -> names::Files<'a> {
    static NEW: BTreeSet<NoteId> = BTreeSet::new();
    local
        .iter()
        .map(|(path, file)| {
            let file = names::File {
                hash: &file.hash,
                ids: mine.get(path).unwrap_or(&NEW),
            };
            (path.as_str(), file)
        })
        .collect()
}

/// Settles the names of two heads' lists and their common ancestor's, which is returned with
/// them.
fn settle_heads(
    ancestor: &BTreeMap<String, ManifestEntry>,
    acc: &mut BTreeMap<String, ManifestEntry>,
    head: &mut BTreeMap<String, ManifestEntry>,
) -> (names::Settled, BTreeMap<String, ManifestEntry>) {
    let settled = names::settle(
        &listed(ancestor),
        &listed(acc),
        &listed(head),
        names::Numbered::Theirs,
        // Heads are merged against their common ancestor, which both descend from.
        names::Ids::TellMoves,
    );
    let mut base = ancestor.clone();
    for (list, gone, moves) in [
        (&mut base, &settled.base_gone, &settled.base),
        (&mut *acc, &settled.ours_gone, &settled.ours),
        (head, &settled.theirs_gone, &settled.theirs),
    ] {
        list.retain(|path, _| !gone.contains(path));
        names::respell(list, moves);
    }
    (settled, base)
}

/// The remote snapshot after head merging.
struct ResolvedRemote {
    files: BTreeMap<String, crate::manifest::ManifestEntry>,
    /// The versions the list leaves out, what this merge could not read with
    /// them (§7.2).
    left_out: LeftOut,
    roster: Vec<RosterEntry>,
    texts: BTreeMap<String, String>,
    conflicts: Vec<ConflictRecord>,
    clashes: Vec<ClashRecord>,
    /// Per clashed path: the other device's name and whole text, for the
    /// history hook's pair snapshot at apply time.
    their_sides: BTreeMap<String, (String, String)>,
}

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// One conditional local write (§7.6 order, FI1). For an existing
    /// file the current on-disk bytes are read at apply time and
    /// hash-checked — never taken from the stat-skip/scan cache. The
    /// history hook then runs with exactly those bytes, before the
    /// conditional write; a refused hook (or a failed hash check)
    /// leaves the file untouched and records nothing. A change landing
    /// between the check and the conditional write leaves one extra
    /// version — harmless next to a destroyed unrecorded one. False =
    /// skipped dirty.
    async fn write_path(
        &mut self,
        path: &str,
        new_bytes: &[u8],
        expected_hash: &str,
        had_old: bool,
    ) -> Result<Result<(), SkipReason>, EngineError> {
        let Ok(vault_path) = VaultPath::new(path) else {
            return Ok(Err(SkipReason::NameNotAllowed));
        };
        let mut replaced = None;
        if had_old {
            let old_bytes = match self.vault.read(&vault_path).await {
                Ok(bytes) if content_hash(&bytes).to_string() == expected_hash => bytes,
                Ok(_) | Err(PortError::NotFound(_)) => {
                    return Ok(Err(SkipReason::ChangedDuringRound));
                }
                Err(error) => return Ok(Err(refused(&error))),
            };
            if self.history.before_overwrite(path, &old_bytes).is_err() {
                return Ok(Err(SkipReason::HistoryRefused));
            }
            replaced = Some(old_bytes);
        }
        match self
            .vault
            .write_if_unchanged(&vault_path, expected_hash, new_bytes)
            .await
        {
            Ok(()) => {
                // A file that cannot be looked at is left out: it then reads as an edit.
                if let Ok(meta) = self.vault.stat(&vault_path).await {
                    self.written.push(Written {
                        path: path.to_string(),
                        left: Some(meta),
                    });
                }
                let mark = CLASH_OPEN.as_bytes();
                if let Some(old_bytes) = replaced
                    && new_bytes.windows(mark.len()).any(|w| w == mark)
                {
                    let devices = self.library_devices().await;
                    self.history
                        .after_clash_write(path, &old_bytes, new_bytes, &devices);
                }
                Ok(Ok(()))
            }
            Err(error) => Ok(Err(refused(&error))),
        }
    }

    /// Which note the host says each file is. None where it does not know.
    fn note_ids(&mut self) -> Result<BTreeMap<String, String>, EngineError> {
        self.history
            .note_ids()
            .map(Option::unwrap_or_default)
            .map_err(|e| EngineError::Port(PortError::Io(e)))
    }

    /// Whether the host's answer is newer than the scan: a tied note at a file the scan did not
    /// see, or a file it moved, or new at a synced path, that changed since. Typing into a note
    /// that stayed is not that. A name in `before`, an answer given before the scan, that the
    /// scan still does not see is no file: a host may go on naming one it cannot look at.
    async fn moved_since_scan(
        &self,
        state: &SyncState,
        scanned: &BTreeMap<String, LocalIndex>,
        hosted: &BTreeMap<String, String>,
        before: &BTreeMap<String, String>,
    ) -> Result<bool, EngineError> {
        let tied: HashMap<&str, &str> = state
            .snapshot
            .iter()
            .filter_map(|(path, entry)| {
                let host = entry.n.iter().find_map(|id| state.known.get(id))?;
                (!host.is_empty()).then_some((host.as_str(), path.as_str()))
            })
            .collect();
        for (path, host) in hosted {
            let at = tied.get(host.as_str()).copied();
            let Some(seen) = scanned.get(path) else {
                if at.is_some() && is_synced(path) && before.get(path) != Some(host) {
                    return Ok(true);
                }
                continue;
            };
            let moved = at.is_some_and(|at| at != path);
            let new_here = state.snapshot.contains_key(path) && at != Some(path);
            if !moved && !new_here {
                continue;
            }
            let file = VaultPath::new(path).map_err(|_| EngineError::BadState)?;
            match self.vault.stat(&file).await {
                Ok(meta) if meta.len == seen.size && meta.modified_ms == seen.modified_ms => {}
                Ok(_) | Err(PortError::NotFound(_)) => return Ok(true),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(false)
    }

    /// Gives a file the other spelling of its name, with its version kept first as before an
    /// overwrite. The bytes do not change.
    async fn respell_file(
        &mut self,
        from: &str,
        to: &str,
        expected_hash: &str,
    ) -> Result<(), SkipReason> {
        let (Ok(source), Ok(target)) = (VaultPath::new(from), VaultPath::new(to)) else {
            return Err(SkipReason::UnwritablePath);
        };
        let bytes = match self.vault.read(&source).await {
            Ok(bytes) if content_hash(&bytes).to_string() == expected_hash => bytes,
            Ok(_) | Err(PortError::NotFound(_)) => return Err(SkipReason::ChangedDuringRound),
            Err(_) => return Err(SkipReason::UnwritablePath),
        };
        if self.history.before_overwrite(from, &bytes).is_err() {
            return Err(SkipReason::HistoryRefused);
        }
        match self.vault.rename(&source, &target).await {
            Ok(()) => {
                // Both names, as the disk now answers to them: one that takes the two for
                // one file still finds it at the old.
                for (path, at) in [(from, &source), (to, &target)] {
                    self.written.push(Written {
                        path: path.to_owned(),
                        left: self.vault.stat(at).await.ok(),
                    });
                }
                self.history
                    .after_rename(from, to, names::renumbered(from, to));
                Ok(())
            }
            Err(PortError::Changed(_) | PortError::NotFound(_) | PortError::AlreadyExists(_)) => {
                Err(SkipReason::ChangedDuringRound)
            }
            Err(_) => Err(SkipReason::UnwritablePath),
        }
    }

    /// Who else is in the library, to name the other version of a clash by.
    /// Whatever cannot be read leaves it unnamed.
    async fn library_devices(&mut self) -> LibraryDevices {
        let listed = self.listed.clone();
        let Ok(present) = self.list_to_publish(&listed).await else {
            return LibraryDevices::default();
        };
        let own = device_fingerprint_text(&self.session.identity.ed_pub());
        let mut others = present.iter().filter(|d| d.fingerprint != own);
        let (Some(other), None) = (others.next(), others.next()) else {
            return LibraryDevices::default();
        };
        let vault_id = self.session.vault_id;
        let removed = match self.client() {
            Ok(client) => client.removed_devices(vault_id).await.ok(),
            Err(_) => None,
        };
        LibraryDevices {
            // By what it last called itself, not what it was called when added.
            other: Some(
                listed
                    .iter()
                    .find(|d| d.fingerprint == other.fingerprint)
                    .unwrap_or(other)
                    .name
                    .clone(),
            ),
            never_a_third: self.session.trust.removed.is_empty()
                && removed.is_some_and(|gone| gone.is_empty()),
        }
    }

    /// One conditional local delete (§7.6 order, FI1), same ordering
    /// as [`Self::write_path`]: apply-time bytes are hash-checked, the
    /// hook runs with them, then the conditional delete. An
    /// already-absent file is the goal state (Ok, no hook).
    async fn remove_path(
        &mut self,
        path: &str,
        expected_hash: &str,
    ) -> Result<Result<(), SkipReason>, EngineError> {
        let Ok(vault_path) = VaultPath::new(path) else {
            return Ok(Err(SkipReason::NameNotAllowed));
        };
        let old_bytes = match self.vault.read(&vault_path).await {
            Ok(bytes) if content_hash(&bytes).to_string() == expected_hash => bytes,
            Ok(_) => return Ok(Err(SkipReason::ChangedDuringRound)),
            Err(PortError::NotFound(_)) => return Ok(Ok(())),
            Err(error) => return Ok(Err(refused(&error))),
        };
        if self.history.before_remove(path, &old_bytes).is_err() {
            return Ok(Err(SkipReason::HistoryRefused));
        }
        match self
            .vault
            .remove_if_unchanged(&vault_path, expected_hash)
            .await
        {
            Ok(()) => {
                self.written.push(Written {
                    path: path.to_string(),
                    left: None,
                });
                self.history.after_remove(path, &old_bytes);
                Ok(Ok(()))
            }
            Err(error) => Ok(Err(refused(&error))),
        }
    }

    /// Bytes for a remote entry: merged text when head merge produced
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

    /// Pull-commit base advance for one path (RC2): the base becomes
    /// `entry` with `entry`'s own bytes as its base text, stored keyed
    /// by the entry hash. The previous entry's base text is dropped.
    async fn commit_remote_base(
        &mut self,
        working: &mut BTreeMap<String, ManifestEntry>,
        path: &str,
        entry: &ManifestEntry,
        remote: &ResolvedRemote,
    ) -> Result<(), EngineError> {
        if let Some(old) = working.get(path)
            && old.h != entry.h
        {
            let old_hash = old.h.clone();
            self.delete_base_text_unref(&old_hash, working, Some(path))
                .await?;
        }
        working.insert(path.to_string(), entry.clone());
        // Base copies are kept for notes only (RC6): only `.md` merges
        // read a base text. A stored copy hashing to the entry is
        // reused without refetching (kill-resume progress, n7).
        if crate::strategy::classify(path) == crate::strategy::MergeStrategy::Markdown3Way
            && self.base_text(&entry.h).await?.is_none()
        {
            let bytes = self.remote_bytes(path, entry, remote).await?;
            self.store_base_text(&entry.h, &bytes).await?;
        }
        self.evict_entry(entry);
        Ok(())
    }

    /// Drops one entry's blob ids from the per-round cache (RC6): a
    /// blob leaves the cache when its path commits.
    fn evict_entry(&mut self, entry: &ManifestEntry) {
        for chunk in &entry.b {
            if let Ok(blob_id) = chunk.parse::<BlobId>() {
                self.blob_cache.remove(&blob_id);
            }
        }
    }

    /// Puts the other side's version at `path`, or takes the file away where
    /// it has none.
    #[allow(clippy::too_many_arguments)]
    async fn take_theirs(
        &mut self,
        path: &str,
        remote: &ResolvedRemote,
        old_file: Option<&LocalFile>,
        skipped_dirty: &mut Vec<String>,
        skip_reasons: &mut Vec<SkipRecord>,
        stopped_unknown_version: &mut bool,
    ) -> Result<(), EngineError> {
        let expected = old_file.map_or_else(String::new, |f| f.hash.clone());
        if let Some(entry) = remote.files.get(path) {
            let bytes = match self.remote_bytes(path, entry, remote).await {
                Ok(bytes) => bytes,
                Err(
                    EngineError::BadState
                    | EngineError::BlobHashMismatch { .. }
                    | EngineError::MissingContent { .. },
                ) => {
                    record_skip(skipped_dirty, skip_reasons, path, SkipReason::BadEntry);
                    return Ok(());
                }
                Err(EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))) => {
                    // Unknown data version (RC7): path skipped
                    // whole, push stops, rest of pull commits.
                    *stopped_unknown_version = true;
                    record_skip(
                        skipped_dirty,
                        skip_reasons,
                        path,
                        SkipReason::UnknownVersion,
                    );
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            match self
                .write_path(path, &bytes, &expected, old_file.is_some())
                .await?
            {
                Ok(()) => {}
                Err(reason) => record_skip(skipped_dirty, skip_reasons, path, reason),
            }
        } else if old_file.is_some()
            && let Err(reason) = self.remove_path(path, &expected).await?
        {
            record_skip(skipped_dirty, skip_reasons, path, reason);
        }
        Ok(())
    }

    /// Applies one planner decision. Skipped paths are recorded and keep
    /// their previous base entry (round transaction, §7.4 revision).
    // Reason: one match over the plan actions with per-action skip
    // recording; splitting it would scatter the failure table (FM4).
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    async fn apply_plan(
        &mut self,
        plan: &crate::planner::PathPlan,
        local: &BTreeMap<String, LocalFile>,
        remote: &ResolvedRemote,
        skipped_dirty: &mut Vec<String>,
        skip_reasons: &mut Vec<SkipRecord>,
        stopped_unknown_version: &mut bool,
        skip_copy_write: bool,
        clashes: &mut Vec<ClashRecord>,
        their_sides: &BTreeMap<String, (String, String)>,
    ) -> Result<(), EngineError> {
        let path = plan.path.as_str();
        let old_file = local.get(path);
        let expected = old_file.map_or_else(String::new, |f| f.hash.clone());
        let had_old = old_file.is_some();
        match &plan.action {
            PlannedAction::KeepOurs => Ok(()),
            PlannedAction::TakeTheirs => {
                self.take_theirs(
                    path,
                    remote,
                    old_file,
                    skipped_dirty,
                    skip_reasons,
                    stopped_unknown_version,
                )
                .await
            }
            PlannedAction::SetAside { copy_path } => {
                if !skip_copy_write {
                    let bytes = match self.local_bytes(path).await {
                        Ok(bytes) if content_hash(&bytes).to_string() == expected => bytes,
                        _ => {
                            let reason = SkipReason::ChangedDuringRound;
                            record_skip(skipped_dirty, skip_reasons, path, reason);
                            return Ok(());
                        }
                    };
                    if let Err(reason) = self.write_path(copy_path, &bytes, "", false).await? {
                        // The note is not replaced without its copy.
                        record_skip(skipped_dirty, skip_reasons, path, reason);
                        record_skip(skipped_dirty, skip_reasons, copy_path, reason);
                        return Ok(());
                    }
                }
                self.take_theirs(
                    path,
                    remote,
                    old_file,
                    skipped_dirty,
                    skip_reasons,
                    stopped_unknown_version,
                )
                .await
            }
            PlannedAction::Merged(text) => {
                // Both whole sides to the history hook before the write
                // (the pair the pick view composes from): local bytes as
                // they stand, the other device's whole text from merge
                // time. Best-effort inside the hook; the clash pair in
                // the note already keeps both versions.
                if !plan.clash_spans.is_empty()
                    && let Some((other_device, remote_text)) = their_sides.get(path)
                {
                    let local_bytes = match VaultPath::new(path) {
                        Ok(p) => self.vault.read(&p).await.unwrap_or_default(),
                        Err(_) => Vec::new(),
                    };
                    self.history
                        .on_clash(path, &local_bytes, remote_text.as_bytes(), other_device);
                }
                match self
                    .write_path(path, text.as_bytes(), &expected, had_old)
                    .await?
                {
                    Ok(()) => record_spans(clashes, path, &plan.clash_spans),
                    Err(reason) => record_skip(skipped_dirty, skip_reasons, path, reason),
                }
                Ok(())
            }
            PlannedAction::ConflictCopy {
                merged_text,
                copy_path,
            } => {
                if !skip_copy_write && let Some(entry) = remote.files.get(path) {
                    let copy_bytes = match self.remote_bytes(path, entry, remote).await {
                        Ok(bytes) => bytes,
                        Err(
                            EngineError::BadState
                            | EngineError::BlobHashMismatch { .. }
                            | EngineError::MissingContent { .. },
                        ) => {
                            record_skip(skipped_dirty, skip_reasons, path, SkipReason::BadEntry);
                            record_skip(
                                skipped_dirty,
                                skip_reasons,
                                copy_path,
                                SkipReason::BadEntry,
                            );
                            return Ok(());
                        }
                        Err(EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))) => {
                            *stopped_unknown_version = true;
                            record_skip(
                                skipped_dirty,
                                skip_reasons,
                                path,
                                SkipReason::UnknownVersion,
                            );
                            record_skip(
                                skipped_dirty,
                                skip_reasons,
                                copy_path,
                                SkipReason::UnknownVersion,
                            );
                            return Ok(());
                        }
                        Err(e) => return Err(e),
                    };
                    match self.write_path(copy_path, &copy_bytes, "", false).await? {
                        Ok(()) => {}
                        Err(reason) => {
                            // Refused copy write skips the whole unit (RC7/RM10):
                            // note and copy are one plan; the note is never
                            // pushed over the remote version.
                            record_skip(skipped_dirty, skip_reasons, path, reason);
                            record_skip(skipped_dirty, skip_reasons, copy_path, reason);
                            return Ok(());
                        }
                    }
                }
                if let Some(text) = merged_text {
                    match self
                        .write_path(path, text.as_bytes(), &expected, had_old)
                        .await?
                    {
                        Ok(()) => {}
                        Err(reason) => record_skip(skipped_dirty, skip_reasons, path, reason),
                    }
                }
                Ok(())
            }
        }
    }

    /// Seals and uploads every not-yet-done chunk of one file (journal
    /// saved before the first PUT and after each chunk acknowledgement;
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
            bytes.chunks(CHUNK_BYTES).collect()
        };
        let mut entry = match journal
            .uploads
            .iter()
            .find(|u| u.path == path && u.hash == hash && u.epoch == self.session.epoch)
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
                    done_chunks: vec![false; chunks.len()],
                    epoch: self.session.epoch,
                }
            }
        };
        if entry.done_chunks.len() != chunks.len() {
            entry.done_chunks = vec![false; chunks.len()];
        }
        // Journal before the first PUT (RC6 append): one small record,
        // so a crash mid-upload resumes by id.
        self.append_journal(journal, JournalRecord::Upload(entry.clone()))
            .await?;
        for (index, chunk) in chunks.iter().enumerate() {
            if entry.done_chunks.get(index).copied().unwrap_or(false) {
                continue;
            }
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
                match self.signed_put(blob_id, &sealed).await {
                    Ok(()) => break,
                    Err(EngineError::Client(ClientError::Rejected {
                        status: 409, code, ..
                    })) if attempts < 3 && code != STALE_EPOCH => {
                        // A send that landed before the process died is
                        // refused because sealing again gives other bytes.
                        if self
                            .fetch_blob_plain(blob_id, Kind::DataBlob)
                            .await
                            .is_ok_and(|held| held == *chunk)
                        {
                            break;
                        }
                        blob_id = BlobId::generate(self.rng)?;
                        entry.blob_ids[index] = blob_id.to_string();
                    }
                    Err(e) => return Err(e),
                }
            }
            entry.done_chunks[index] = true;
            self.append_journal(journal, JournalRecord::Upload(entry.clone()))
                .await?;
        }
        Ok(crate::manifest::ManifestEntry {
            b: entry.blob_ids,
            sz: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            h: hash,
            n: BTreeSet::new(),
            extra: serde_json::Map::new(),
        })
    }
}

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// H2 restore: writes back every synced copy in the base that is missing
    /// locally (the deletions a paused round refused), discarding those local
    /// deletions. Returns how many files came back. A path that reappeared
    /// meanwhile is left alone. One whose content the server does not have
    /// stops being a base, so that its absence is not sent as a deletion.
    ///
    /// # Errors
    /// [`EngineError`] on a port, transport or blob failure.
    pub async fn restore_from_base(&mut self) -> Result<usize, EngineError> {
        let mut state = self.load_state().await?;
        let mut journal = self.load_journal().await?;
        replay_commits(&journal, &mut state);
        if state.snapshot.is_empty() {
            return Ok(0);
        }
        let mut present: BTreeSet<String> = BTreeSet::new();
        for path in self.vault.list("").await? {
            let text = path.as_str().to_string();
            if is_synced(&text) {
                present.insert(text);
            }
        }
        let mut restored = 0usize;
        let mut lost = Vec::new();
        for (path, entry) in &state.snapshot {
            if !is_synced(path) || present.contains(path) || entry.h.is_empty() {
                continue;
            }
            let bytes = match self.base_text(&entry.h).await? {
                Some(bytes) => bytes,
                None => match self.fetch_entry_text(path, entry).await {
                    Ok(bytes) => bytes,
                    Err(
                        EngineError::BadState
                        | EngineError::BlobHashMismatch { .. }
                        | EngineError::MissingContent { .. },
                    ) => {
                        lost.push(path.clone());
                        continue;
                    }
                    Err(error) => return Err(error),
                },
            };
            let vault_path = VaultPath::new(path).map_err(|_| EngineError::BadState)?;
            match self.vault.write_if_unchanged(&vault_path, "", &bytes).await {
                Ok(()) => restored += 1,
                Err(PortError::Changed(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if !lost.is_empty() {
            for path in &lost {
                state.snapshot.remove(path);
            }
            self.save_state_and_compact(&state, &mut journal).await?;
        }
        Ok(restored)
    }

    /// The person's answer to [`EngineError::Rollback`]: takes the server
    /// as it is now as the history to carry on from. Nothing is sent and no
    /// note changes here; the next [`Self::sync_round`] merges from a base
    /// chosen so that it can neither delete nor replace newer text.
    ///
    /// A path on both sides starts from what this device last synced when
    /// the server still holds exactly that, or got it again from another
    /// device since the newest state both have held, else from that state,
    /// else from nothing, as when joining (both versions are kept). A path on
    /// one side only is copied to the other.
    ///
    /// Stopping it at any point is safe: until the last write the device
    /// still reports the older server, and running it again gives the same
    /// base.
    ///
    /// Returns the fingerprints of the devices the server signed out while the
    /// removed ones were removed again.
    ///
    /// # Errors
    /// [`EngineError`] on transport, graph, manifest, crypto or vault failure.
    pub async fn merge_with_server(&mut self) -> Result<Vec<String>, EngineError> {
        self.merge(true).await
    }

    /// [`Self::merge_with_server`]. `remove_again` is false for a join,
    /// which sends nothing before the first round.
    // Reason: one sequence; what is saved, and after what, is its point.
    #[allow(clippy::too_many_lines)]
    async fn merge(&mut self, remove_again: bool) -> Result<Vec<String>, EngineError> {
        // Keys first: a server restored to before a removal has an older key.
        // Nothing is saved until the removed devices are gone again, so a
        // refusal leaves the device where it stopped.
        let listed = self.load_state().await?.roster;
        let mut client = Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?;
        let mut keys = client
            .follow_keys(
                &self.session,
                Follow {
                    since: "0",
                    known: &listed,
                    rewind: true,
                    recovery: None,
                },
            )
            .await
            .map_err(keys_error)?;
        let held = self.session.swap_keys(&keys);
        let mut back_again = false;
        let mut signed_out = Vec::new();
        // Before a returned device is removed again: these are not returned.
        let vault_id = self.session.vault_id;
        let own = self.session.identity.cloned();
        self.client()?
            .unhear_removed(vault_id, &own, &keys.retracted)
            .await?;
        // While a Recover's key change waits, only it wraps a key: to the
        // devices the person kept.
        if remove_again && self.session.recover.is_none() {
            match self.remove_returned(&listed, &keys).await {
                Ok(Some((mut new, went))) => {
                    signed_out = went;
                    new.removed.append(&mut keys.removed);
                    new.listed = std::mem::take(&mut keys.listed);
                    back_again = true;
                    self.session.swap_keys(&new);
                    keys = new;
                }
                Ok(None) => {}
                Err(error) => {
                    self.session.swap_keys(&held);
                    return Err(error);
                }
            }
        }
        let mut client = Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?;
        client
            .adopt_keys(&mut self.session, keys, Vec::new())
            .await?;
        self.blob_cache.clear();
        let mut state = self.load_state().await?;
        let journal = self.load_journal().await?;
        replay_commits(&journal, &mut state);
        // The server read from the start, with none of the manifests this
        // device remembers: some of those are not on it any more.
        let mut scratch = SyncState::default();
        let passed_over = self.passed_over();
        let Pulled {
            mut graph,
            last,
            new_history,
            behind,
            ..
        } = self
            .pull_feed(&mut scratch, "0", None, None, &passed_over)
            .await?;
        let heads = self.fold_settled(&mut scratch, &mut graph).await?.heads;
        state.unread |= scratch.skipped.difference(&state.skipped).next().is_some();
        state.skipped = scratch.skipped;
        state.unread_in_a_row = scratch.unread_in_a_row;
        state.read_theirs |= scratch.read_theirs;
        state.missing.clear();
        // What a returned device wrote while it was let back in stays: a server
        // that went back cannot tell it from what was written before.
        state.came_back |= back_again;
        let theirs = crate::graph::entry_merge_snapshot(&graph, &heads)?;
        // News of a removal can come this way, late: by a server that went
        // back.
        let start = self.session.trust.history;
        let new_history =
            new_history.filter(|_| start.is_some_and(|start| state.history < start.epoch));
        let reached = match &new_history {
            Some(root) => self
                .unseen_by(root, &state.synced, &state.snapshot, &graph)
                .await?
                .map(|reached| (root, reached)),
            None => None,
        };
        // This device's copies of manifests the server lost are sealed under
        // the keys it held, which may not be the server's.
        let current = self.session.swap_keys(&held);
        let common = self
            .common_manifests(state.applied.as_deref(), &graph)
            .await;
        let unseen = match &reached {
            Some((root, reached)) => self
                .held_unseen(&state.synced, reached)
                .await
                .map(|unseen| Some((*root, unseen))),
            None => Ok(None),
        };
        self.session.swap_keys(&current);
        let common = common?;
        if let Some((root, unseen)) = unseen? {
            state.came_back |= self.put_back_own_words(root, &unseen).await?;
        }
        self.forget_copies(&behind).await?;
        let shared = crate::graph::entry_merge_snapshot(&graph, &common)?;
        // What was written on the server after that state. Without one, a
        // version there may be older than what this device had synced.
        let held_before = reachable_from(&graph, &common);
        let since: Vec<&DeltaManifest> = reachable_from(&graph, &heads)
            .difference(&held_before)
            .filter(|_| !common.is_empty())
            .filter_map(|id| graph.get(id)?.delta.as_ref())
            .collect();
        let (local, ..) = self
            .scan_local(&state.local_index, state.last_scan_ms)
            .await?;
        let mut base = BTreeMap::new();
        for path in local.keys() {
            let Some(their) = theirs.get(path) else {
                continue;
            };
            // What this device last synced, where the server has it now or got
            // it again from another device: theirs was made from it.
            let synced = state.snapshot.get(path).and_then(|mine| {
                std::iter::once(their)
                    .chain(since.iter().filter_map(|delta| delta.upserts.get(path)))
                    .find(|entry| entry.h == mine.h)
            });
            if let Some(entry) = synced.or_else(|| shared.get(path)) {
                base.insert(path.clone(), entry.clone());
            }
        }
        let old_snapshot = std::mem::replace(&mut state.snapshot, base);
        let old_manifests = std::mem::take(&mut state.manifest_ids);
        state.cursor = "0".into();
        state.head = heads.first().cloned();
        state.since_snapshot = 0;
        state.history = self.session.trust.history.map_or(0, |start| start.epoch);
        state.synced = named_heads(&graph, &heads);
        self.save_state(&state).await?;
        // Moving the start past every record empties the journal in one
        // write: its uploads and sealed manifest belong to the lost history.
        self.state_store
            .put(
                &journal_base_key(self.session.vault_id),
                journal.seq.to_string().as_bytes(),
            )
            .await?;
        // The last write: from here the device accepts this server.
        match &last {
            Some(seen) => self.save_seen(seen).await?,
            None => {
                self.state_store
                    .delete(&seen_key(self.session.vault_id))
                    .await?;
            }
        }
        for seq in journal.base..journal.seq {
            self.state_store
                .delete(&journal_log_key(self.session.vault_id, seq))
                .await?;
        }
        for id in old_manifests.iter().filter(|id| !graph.contains_key(*id)) {
            self.state_store
                .delete(&sealed_key(self.session.vault_id, id))
                .await?;
        }
        for entry in old_snapshot.values() {
            self.delete_base_text_unref(&entry.h, &state.snapshot, None)
                .await?;
        }
        self.blob_cache.clear();
        Ok(signed_out)
    }

    /// Removes again whatever removed device the server has let back in.
    async fn remove_returned(
        &mut self,
        listed: &[RosterEntry],
        keys: &Keys,
    ) -> Result<Option<(Keys, Vec<String>)>, EngineError> {
        let vault_id = self.session.vault_id;
        let mut gone = self.client()?.removed_devices(vault_id).await?;
        gone.extend(keys.removed.iter().map(|fingerprint| RemovedDevice {
            fingerprint: fingerprint.clone(),
            name: String::new(),
        }));
        if gone.is_empty() {
            return Ok(None);
        }
        let listed: Vec<RosterEntry> = listed.iter().chain(&keys.listed).cloned().collect();
        // From the server alone: it may have gone back, and what this device
        // remembers of it says nothing about what it holds now.
        self.rotate(
            &gone,
            &listed,
            &keys.removed,
            Removal::Merge,
            SyncState::default(),
            None,
        )
        .await
    }

    /// The newest manifests the server holds that are, or came before, the
    /// state this device last held in full. Lost ones are followed back
    /// through this device's own copies.
    async fn common_manifests(
        &self,
        from: Option<&str>,
        server: &BTreeMap<String, GraphManifest>,
    ) -> Result<Vec<String>, EngineError> {
        let mut common = Vec::new();
        let mut visited = BTreeSet::new();
        let mut stack: Vec<String> = from.into_iter().map(str::to_string).collect();
        while let Some(id) = stack.pop() {
            if !visited.insert(id.clone()) {
                continue;
            }
            if server.contains_key(&id) {
                common.push(id);
                continue;
            }
            let Ok(blob_id) = id.parse::<BlobId>() else {
                continue;
            };
            let key = sealed_key(self.session.vault_id, &id);
            let Some(sealed) = self.state_store.get(&key).await? else {
                continue;
            };
            if let Ok(node) = self.decode_manifest(blob_id, &sealed) {
                stack.extend(node.parents);
            }
        }
        Ok(common)
    }

    /// Follows the server's keys (§7.2 "Removing a device"), saving them
    /// before anything is sealed or opened with them.
    async fn catch_up(&mut self, since: &str, known: &[RosterEntry]) -> Result<(), EngineError> {
        let mut client = Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?;
        client
            .catch_up(&mut self.session, since, known)
            .await
            .map_err(keys_error)
    }

    /// The device list this device would publish over `listed`: those, the
    /// ones it approved itself and itself, without any that were removed. A
    /// device names itself: the name listed for another one stays.
    async fn list_to_publish(
        &mut self,
        listed: &[RosterEntry],
    ) -> Result<Vec<RosterEntry>, EngineError> {
        let vault_id = self.session.vault_id;
        let removed = self.client()?.removed_devices(vault_id).await?;
        let mut roster = listed.to_vec();
        let own = own_roster_entry(&self.session.identity, &self.config.device_name);
        for entry in self.session.roster.iter().chain(std::iter::once(&own)) {
            match roster
                .iter_mut()
                .find(|r| r.fingerprint == entry.fingerprint)
            {
                Some(existing) => {
                    let listed_name = std::mem::take(&mut existing.name);
                    existing.replace_with(entry.clone());
                    if existing.fingerprint != own.fingerprint && !listed_name.is_empty() {
                        existing.name = listed_name;
                    }
                }
                None => roster.push(entry.clone()),
            }
        }
        roster.retain(|r| !removed.iter().any(|d| d.fingerprint == r.fingerprint));
        Ok(roster)
    }

    /// Makes the key change a Recover leaves to be made (§7.2): the devices it
    /// signed out still hold the old key. The new one goes to this device and
    /// to those the person kept, and to no other, whatever the server lists
    /// now. No local file is read or written. Every round and first-sync check
    /// starts with this; it does nothing when no change is owed, or nothing
    /// may be sent.
    ///
    /// Returns the fingerprints of the devices the server signed out now.
    ///
    /// # Errors
    /// [`EngineError`] on transport failure or a server refusal. The change is
    /// still owed, and until it is made this device only reads.
    pub async fn change_key_after_recover(&mut self) -> Result<Vec<String>, EngineError> {
        let mut tries = 0;
        while self.session.recover.is_some() && !self.read_only {
            tries += 1;
            let state = self.load_state().await?;
            self.catch_up(&state.cursor, &state.roster).await?;
            match self.change_key().await {
                Err(error) if is_moved(&error) && tries < 3 => {}
                done => return done,
            }
        }
        Ok(Vec::new())
    }

    /// One try at [`Self::change_key_after_recover`].
    async fn change_key(&mut self) -> Result<Vec<String>, EngineError> {
        // The record may have been taken already, and the reply lost.
        let Some(choice) = self.session.recover.clone() else {
            return Ok(Vec::new());
        };
        let passed_over = self.passed_over();
        let own = own_roster_entry(&self.session.identity, &self.config.device_name);
        let roster: Vec<RosterEntry> = choice.stays.iter().cloned().chain([own]).collect();
        let recipients: Vec<Recipient> = roster
            .iter()
            .filter_map(entry_fingerprint)
            .map(|(_, recipient)| recipient)
            .collect();
        let remove = choice
            .out
            .iter()
            .map(|fp| {
                <[u8; 16]>::try_from(b64_decode(fp)?.as_slice()).map_err(|_| EngineError::BadState)
            })
            .collect::<Result<Vec<_>, EngineError>>()?;
        // A list under the key the kept devices hold: they take a record only
        // from a device in a list they have read.
        let state = self.load_state().await?;
        let seen = self.load_seen().await?;
        let epoch = self.session.epoch;
        let (list, _) = self
            .server_copy(
                state,
                seen,
                &passed_over,
                Removal::Merge,
                epoch,
                roster.clone(),
            )
            .await?;
        let current = self.session.vault_key.clone();
        self.put_copy(Kind::SnapshotManifest, &current, epoch, &list)
            .await?;
        let key = self.client()?.new_vault_key()?;
        let state = self.load_state().await?;
        let seen = self.load_seen().await?;
        let (root, after) = self
            .send_root(state, seen, &passed_over, roster, &key, Removal::Merge)
            .await?;
        // A kept device removed while the person chose is signed out already:
        // it is said with the others.
        let listed = self.server_devices().await?;
        let gone_before: Vec<String> = choice
            .stays
            .iter()
            .map(|entry| entry.fingerprint.clone())
            .filter(|fingerprint| !listed.contains(fingerprint))
            .collect();
        let mut client = Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?;
        let (keys, signed_out) = client
            .post_key_record(&self.session, key, root, &recipients, &remove, after)
            .await?;
        client
            .adopt_keys(&mut self.session, keys, Vec::new())
            .await?;
        Ok(signed_out.into_iter().chain(gone_before).collect())
    }

    /// The fingerprints of the devices the server lets in.
    async fn server_devices(&mut self) -> Result<Vec<String>, EngineError> {
        let path = format!("/v1/vaults/{}/devices", self.session.vault_id);
        let body = self.signed_get(&path).await?;
        let reply: serde_json::Value =
            serde_json::from_slice(&body).map_err(|_| EngineError::BadState)?;
        let rows = reply["devices"].as_array().ok_or(EngineError::BadState)?;
        rows.iter()
            .map(|row| {
                row["fingerprint"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or(EngineError::BadState)
            })
            .collect()
    }

    /// Splits the server's devices, `gone` aside, into those a new key can be
    /// wrapped to and those it cannot. A key goes only to a wrap key the
    /// device signed itself: the device being removed writes lists too, and
    /// the server may help it.
    fn split_recipients(
        server: &[String],
        known: &[RosterEntry],
        gone: &[&str],
    ) -> (Vec<Recipient>, Vec<String>) {
        let mut recipients = Vec::new();
        let mut left = Vec::new();
        for device in server {
            if gone.contains(&device.as_str()) {
                continue;
            }
            let trusted = known
                .iter()
                .filter(|entry| entry.fingerprint == *device && signed_its_wrap_key(entry))
                .find_map(entry_fingerprint);
            match trusted {
                Some((_, recipient)) => recipients.push(recipient),
                None => left.push(device.clone()),
            }
        }
        (recipients, left)
    }

    /// The devices on the server that a removal of `gone` could not give the
    /// new key: no list here names them, or names another wrap key. They have
    /// to be removed too and added again. To name before the person confirms.
    ///
    /// # Errors
    /// [`EngineError`] on transport failure or a malformed reply.
    pub async fn unlisted_devices(&mut self, gone: &[String]) -> Result<Vec<String>, EngineError> {
        let listed = self.load_state().await?.roster;
        let known = self.list_to_publish(&listed).await?;
        let server = self.server_devices().await?;
        let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
        Ok(Self::split_recipients(&server, &known, &gone).1)
    }

    /// Removes devices (§7.2 "Removing a device"): the server drops them, and
    /// everything saved from now on is sealed with a new key they never get.
    ///
    /// Run a round first. One that could not finish does not stop the
    /// removal, unless this device is in no list yet: the others believe a
    /// removal only from a device in a list they have opened. `gone` names
    /// the devices the person confirmed, those of [`Self::unlisted_devices`]
    /// included. No device is left on the server without the key: one that
    /// cannot be given it goes too.
    ///
    /// Returns the fingerprints of every device the server signed out, so that
    /// one the person did not choose can be said.
    ///
    /// # Errors
    /// [`EngineError`] on transport failure or a server refusal, and
    /// [`EngineError::Rollback`] when the server went back. Nothing was removed, unless saving the new key failed: then the next round
    /// finds it on the server.
    pub async fn remove_devices(
        &mut self,
        gone: &[RemovedDevice],
    ) -> Result<Vec<String>, EngineError> {
        // A removal's key goes to every device the server lists: what a
        // Recover owes is made first, for those the person kept.
        let mut signed_out = self.change_key_after_recover().await?;
        let state = self.load_state().await?;
        let own = device_fingerprint_text(&self.session.identity.ed_pub());
        if !state.roster.iter().any(|r| r.fingerprint == own) {
            return Err(EngineError::NotListed);
        }
        // Keep a name to say later, when the caller had none.
        let mut gone = gone.to_vec();
        for device in gone.iter_mut().filter(|d| d.name.is_empty()) {
            if let Some(entry) = state
                .roster
                .iter()
                .find(|r| r.fingerprint == device.fingerprint)
            {
                device.name.clone_from(&entry.name);
            }
        }
        let mut tries = 0;
        let mut removal = Removal::Asked;
        loop {
            tries += 1;
            self.catch_up(&state.cursor, &state.roster).await?;
            let vault_id = self.session.vault_id;
            let recorded: Vec<String> = self
                .client()?
                .removed_devices(vault_id)
                .await?
                .into_iter()
                .map(|device| device.fingerprint)
                .collect();
            let from = self.load_state().await?;
            let seen = self.load_seen().await?;
            match self
                .rotate(&gone, &state.roster, &recorded, removal, from, seen)
                .await
            {
                // A round takes in what arrived, and merges changes two
                // devices sent at once. One that cannot finish says why at
                // the next try.
                Err(error) if is_moved(&error) && tries < 3 => {
                    // Nobody reads this round's report: what it would say
                    // is kept for the next one.
                    let round = self.sync_round().await;
                    // A full server takes no joined version from a round, and
                    // still takes the removal: it does not wait for one then.
                    let no_room = match &round {
                        Ok(report) => report
                            .refusal
                            .as_ref()
                            .is_some_and(|refusal| refusal.code == STORAGE_FULL),
                        Err(error) => is_no_room(error),
                    };
                    if no_room {
                        removal = Removal::AskedNoRoom;
                    }
                    if let Ok(report) = round
                        && (report.came_back || report.unread || !report.missing.is_empty())
                    {
                        let mut state = self.load_state().await?;
                        state.came_back |= report.came_back;
                        state.unread |= report.unread;
                        for path in &report.missing {
                            state.missing.remove(path);
                        }
                        self.save_state(&state).await?;
                    }
                }
                Err(error) => return Err(error),
                Ok(removed) => {
                    let mut client = Client::try_new(
                        self.http,
                        self.secrets,
                        self.clock,
                        self.config.clone(),
                        self.rng,
                    )?;
                    // Under the names the person saw, before the record's
                    // own are noted. One write with the new key.
                    if let Some((keys, went)) = removed {
                        client.adopt_keys(&mut self.session, keys, gone).await?;
                        signed_out.extend(went);
                    } else {
                        client.note_removed(&mut self.session, gone).await?;
                    }
                    return Ok(signed_out);
                }
            }
        }
    }

    /// Posts the record that removes those of `gone` the server still lets
    /// in, and those no key record removes yet (`recorded`): a server that
    /// went back, or one hiding a device, does not list one that still holds
    /// the key. The new key is wrapped to every other device that both the
    /// server and a list here name; one that cannot be given it is removed in
    /// the same record. `None` when nothing is left to remove, and otherwise
    /// the new keys with who the server signed out.
    ///
    /// The record goes with the root of the history it starts: the library as
    /// the server holds it, read on from `from` and checked against `seen`.
    async fn rotate(
        &mut self,
        gone: &[RemovedDevice],
        listed: &[RosterEntry],
        recorded: &[String],
        removal: Removal,
        from: SyncState,
        seen: Option<LastSeen>,
    ) -> Result<Option<(Keys, Vec<String>)>, EngineError> {
        let server = self.server_devices().await?;
        let gone: BTreeSet<&str> = gone.iter().map(|d| d.fingerprint.as_str()).collect();
        let mut remove: Vec<&str> = gone
            .iter()
            .copied()
            .filter(|fp| server.iter().any(|d| d == fp) || !recorded.iter().any(|r| r == fp))
            .collect();
        if remove.is_empty() {
            return Ok(None);
        }
        let known = self.list_to_publish(listed).await?;
        let mut gone: Vec<&str> = gone.into_iter().collect();
        let (recipients, left) = Self::split_recipients(&server, &known, &gone);
        remove.extend(left.iter().map(String::as_str));
        gone.extend(left.iter().map(String::as_str));
        let remove = remove
            .into_iter()
            .map(|fp| {
                <[u8; 16]>::try_from(b64_decode(fp)?.as_slice()).map_err(|_| EngineError::BadState)
            })
            .collect::<Result<Vec<_>, EngineError>>()?;
        self.confirm_recovery_copy(&known).await?;
        let removing: BTreeSet<[u8; 16]> = remove.iter().copied().collect();
        let key = self.client()?.new_vault_key()?;
        let staying = known
            .into_iter()
            .filter(|entry| !gone.contains(&entry.fingerprint.as_str()))
            .collect();
        let (root, after) = self
            .send_root(
                from,
                seen,
                &PassedOver::These(removing),
                staying,
                &key,
                removal,
            )
            .await?;
        let mut client = Client::try_new(
            self.http,
            self.secrets,
            self.clock,
            self.config.clone(),
            self.rng,
        )?;
        let removed = client
            .post_key_record(&self.session, key, root, &recipients, &remove, after)
            .await?;
        Ok(Some(removed))
    }

    /// Sends the first manifest of the history a removal starts, sealed with
    /// the new `key`. The server holds it back until the record names it, so
    /// both arrive or neither. It is made afresh for every try and never sent
    /// twice: the server takes a root only for the key to come. Returns it
    /// with the feed number it was built up to.
    async fn send_root(
        &mut self,
        from: SyncState,
        seen: Option<LastSeen>,
        passed_over: &PassedOver,
        roster: Vec<RosterEntry>,
        key: &VaultKey,
        removal: Removal,
    ) -> Result<(HistoryRoot, u64), EngineError> {
        let epoch = self
            .session
            .epoch
            .checked_add(1)
            .ok_or(EngineError::Client(ClientError::WrongState(
                "out of key epochs",
            )))?;
        let (encoded, after) = self
            .server_copy(from, seen, passed_over, removal, epoch, roster)
            .await?;
        let (blob_id, hash) = self
            .put_copy(Kind::RootManifest, key, epoch, &encoded)
            .await?;
        Ok((HistoryRoot { blob_id, hash }, after))
    }

    /// Seals, signs and sends a manifest made of the server's history, outside
    /// the upload journal: a stop leaves nothing to resend.
    async fn put_copy(
        &mut self,
        kind: Kind,
        key: &VaultKey,
        epoch: u16,
        encoded: &[u8],
    ) -> Result<(BlobId, [u8; 32]), EngineError> {
        let vault_id = self.session.vault_id;
        let blob_id = BlobId::generate(self.rng)?;
        let sealed = delu_crypt::seal(
            self.rng,
            key.as_bytes(),
            kind,
            epoch,
            vault_id,
            blob_id,
            encoded,
        )?;
        let identity = self.session.identity.cloned();
        let (sealed, hash) = sign_change(&identity.signing, vault_id, blob_id, sealed)?;
        let path = format!("/v1/vaults/{vault_id}/blobs/{blob_id}");
        self.client()?
            .call_for_engine(HttpMethod::Put, &path, &sealed, Some(&identity), false)
            .await?;
        Ok((blob_id, hash))
    }

    /// The library as the server holds it, merged, never this device's
    /// unsynced files, as an encoded manifest of `epoch` naming `roster`, with
    /// the feed number it was built up to. Read on from `from` and checked
    /// against `seen`.
    ///
    /// Two versions not yet joined are left to a round where the person asked
    /// for a removal and the server has room for one. Else they are joined
    /// entry by entry, and the manifest names only those it holds whole, so
    /// that a device with another keeps both texts.
    // Reason: one manifest from one read of the feed.
    #[allow(clippy::too_many_lines)]
    async fn server_copy(
        &mut self,
        mut from: SyncState,
        seen: Option<LastSeen>,
        passed_over: &PassedOver,
        removal: Removal,
        epoch: u16,
        roster: Vec<RosterEntry>,
    ) -> Result<(Vec<u8>, u64), EngineError> {
        let cursor = from.cursor.clone();
        // A newer version's change from a device being removed is passed
        // over; from one that stays, the copy would be missing it.
        let Pulled {
            mut graph,
            stopped,
            last,
            ..
        } = self
            .pull_feed(&mut from, &cursor, None, seen.as_ref(), passed_over)
            .await?;
        if stopped {
            return Err(EngineError::UpdateNeeded);
        }
        let (folded, mut files, parents) = loop {
            let merged = fold(&graph).and_then(|folded| {
                let (files, whole) = crate::graph::join_heads(&graph, &folded.heads)?;
                let heads: Vec<_> = folded
                    .heads
                    .iter()
                    .map(|head| snapshot_at(&graph, head))
                    .collect::<Result<_, _>>()?;
                Ok((folded, files, whole, heads))
            });
            match merged {
                Ok((folded, files, whole, heads)) => {
                    // Two changes sent at once and not merged yet: a round
                    // does that, and the removal is tried again. Only one the
                    // person asked for can: Merge and sync's rounds stop on
                    // the server that went back.
                    if removal == Removal::Asked
                        && !heads
                            .iter()
                            .all(|head| crate::graph::entries_content_equal(head, &files))
                    {
                        return Err(EngineError::Client(ClientError::Rejected {
                            status: 409,
                            code: "changes_arrived".into(),
                            retry_after_secs: None,
                        }));
                    }
                    break (folded, files, whole);
                }
                Err(
                    error @ (crate::graph::GraphError::MissingParent(_)
                    | crate::graph::GraphError::NeedsRefetch(_)),
                ) => {
                    match self
                        .refetch_for_error("root", &mut from, &mut graph, error)
                        .await?
                    {
                        RefetchOutcome::Gap(Some(id)) => leave_out(id, &mut from, &mut graph),
                        RefetchOutcome::Gap(None) | RefetchOutcome::Fetched(0) => {
                            return Err(EngineError::BadState);
                        }
                        RefetchOutcome::Fetched(_) => {}
                    }
                }
                Err(error) => return Err(error.into()),
            }
        };
        // A file whose content the server does not have keeps the version this
        // device last had of it. Only a removal the person asked for reads what
        // it has not applied; Merge and sync goes by what was found missing.
        let found = self.load_state().await?.missing;
        let mut left_out = folded.left_out;
        let mut unsure = Vec::new();
        for (path, entry) in &files {
            let applied = from
                .snapshot
                .get(path)
                .is_some_and(|base| base.h == entry.h);
            if found.get(path) == Some(&entry.h) || (removal != Removal::Merge && !applied) {
                unsure.push((path.clone(), entry.clone()));
            }
        }
        for (path, entry) in unsure {
            let held = self.fetch_entry_text(&path, &entry).await;
            self.blob_cache.clear();
            match held {
                Ok(_) => {}
                Err(
                    EngineError::BadState
                    | EngineError::BlobHashMismatch { .. }
                    | EngineError::MissingContent { .. },
                ) => {
                    let earlier = from.snapshot.get(&path).filter(|e| !e.h.is_empty());
                    let kept = earlier.map(|e| e.h.as_str());
                    let (names, whole) = versions_since(&graph, &folded.heads, &path, kept);
                    // Where what is behind cannot be told, the entry stays:
                    // who holds it matches it, and the others wait.
                    if !whole {
                        continue;
                    }
                    match earlier {
                        Some(earlier) => files.insert(path.clone(), earlier.clone()),
                        None => files.remove(&path),
                    };
                    if !names.is_empty() {
                        left_out.entry(path).or_default().extend(names);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        // What this read left out is said by the next round.
        if from.unread {
            let mut state = self.load_state().await?;
            state.unread = true;
            self.save_state(&state).await?;
        }
        let encoded = SnapshotManifest {
            v: crate::manifest::MANIFEST_VERSION,
            key_epoch: epoch,
            at: self.clock.now_ms(),
            device: device_fingerprint_text(&self.session.identity.ed_pub()),
            device_name: self.config.device_name.clone(),
            parent_hashes: parents
                .iter()
                .filter_map(|id| Some((id.clone(), hex_encode(&graph.get(id)?.hash))))
                .collect(),
            parents,
            files: files
                .into_iter()
                .filter(|(path, _)| is_synced(path) && VaultPath::new(path).is_ok())
                .collect(),
            roster,
            left_out,
            extra: folded.extra,
        }
        .encode();
        if encoded.len() > MAX_SNAPSHOT_BYTES {
            return Err(EngineError::BadState);
        }
        Ok((encoded, last.map_or(0, |row| row.seq)))
    }

    /// Refuses to wrap a new key to a recovery public key that only the
    /// device which added this one vouches for.
    async fn confirm_recovery_copy(&mut self, known: &[RosterEntry]) -> Result<(), EngineError> {
        let Some(from) = self.session.recovery_from.clone() else {
            return Ok(());
        };
        let vault_id = self.session.vault_id;
        let held = self.client()?.server_recovery_public(vault_id).await?;
        if held == Some(self.session.recovery_public) {
            return Ok(());
        }
        let added_by = known
            .iter()
            .find(|r| r.fingerprint == from && !r.name.is_empty())
            .map_or(from, |r| r.name.clone());
        Err(EngineError::RecoveryKeyDiffers { added_by })
    }

    /// Devices this one knows were removed that the server lists again, as a
    /// server restored from an older backup does. Asks the server only when
    /// there is one.
    ///
    /// # Errors
    /// [`EngineError`] on transport failure or a malformed reply.
    pub async fn returned_devices(&mut self) -> Result<Vec<RemovedDevice>, EngineError> {
        let vault_id = self.session.vault_id;
        let mut removed = self.client()?.removed_devices(vault_id).await?;
        if removed.is_empty() {
            return Ok(removed);
        }
        let listed = self.server_devices().await?;
        removed.retain(|device| listed.contains(&device.fingerprint));
        Ok(removed)
    }

    /// Counts how this folder's notes stand against the synced copy, for the
    /// screen that asks before the first round. It only reads: no file in
    /// the folder changes and nothing is uploaded.
    ///
    /// A device that joins again may still hold what it saw before the
    /// server was restored. Joining is the person's word to take the server
    /// as it is, so that history is merged here as
    /// [`Self::merge_with_server`] does.
    ///
    /// # Errors
    /// [`EngineError`] on transport, graph, manifest, crypto or vault failure.
    pub async fn join_preview(&mut self) -> Result<JoinPreview, EngineError> {
        // A Recover's key change comes first. One that cannot be made leaves
        // this device reading only, which is all that counting does.
        let signed_out = self
            .change_key_after_recover()
            .await
            .map_or(0, |went| went.len());
        let mut preview = match self.count_shared().await {
            Err(EngineError::Rollback) => {
                self.merge(false).await?;
                self.count_shared().await
            }
            other => other,
        }?;
        preview.signed_out = signed_out;
        Ok(preview)
    }

    async fn count_shared(&mut self) -> Result<JoinPreview, EngineError> {
        let state = self.load_state().await?;
        let seen = self.load_seen().await?;
        // The whole feed: what an earlier stay kept need not join up with
        // what is read after being added again.
        let mut scratch = SyncState {
            roster: state.roster.clone(),
            ..SyncState::default()
        };
        let passed_over = self.passed_over();
        let Pulled { graph, behind, .. } = self
            .pull_feed(&mut scratch, "0", None, seen.as_ref(), &passed_over)
            .await?;
        self.forget_copies(&behind).await?;
        let mut graph = graph;
        let remote = self.fold_settled(&mut scratch, &mut graph).await?.files;
        let (local, ..) = self
            .scan_local(&state.local_index, state.last_scan_ms)
            .await?;
        let is_note = |path: &str| {
            crate::strategy::classify(path) == crate::strategy::MergeStrategy::Markdown3Way
                && !is_own_file(path)
                && is_synced(path)
        };
        let mut preview = JoinPreview::default();
        for (path, file) in local.iter().filter(|(path, _)| is_note(path)) {
            match remote.get(path) {
                Some(theirs) if theirs.h == file.hash => preview.same += 1,
                Some(_) => preview.differ += 1,
                None => preview.only_here += 1,
            }
        }
        preview.only_there = remote
            .keys()
            .filter(|path| is_note(path) && !local.contains_key(*path))
            .count();
        Ok(preview)
    }

    /// Moves what is said once from `state` into `report`, and keeps what the
    /// server did not have. Says whether `state` changed.
    fn take_notes(&mut self, state: &mut SyncState, report: &mut RoundReport, again: bool) -> bool {
        let lost = std::mem::take(&mut self.lost);
        report.missing = lost
            .iter()
            .filter(|(path, hash)| state.missing.get(*path) != Some(*hash))
            .map(|(path, _)| path.clone())
            .collect();
        report.came_back = std::mem::take(&mut state.came_back);
        report.unread = std::mem::take(&mut state.unread);
        // One bad change after good ones is only left out.
        report.nothing_read = state.unread_in_a_row > usize::from(state.read_theirs);
        let mut kept = if again {
            BTreeMap::new()
        } else {
            state.missing.clone()
        };
        kept.extend(lost);
        let changed = report.came_back || report.unread || kept != state.missing;
        state.missing = kept;
        changed
    }

    /// Ends a round whose key was replaced under it: what was pulled is
    /// saved, and the next round follows the new key and pushes.
    fn cut_short(&mut self, mut report: RoundReport, state: &SyncState) -> RoundReport {
        report.pending_push = true;
        report.head = state.head.as_ref().and_then(|h| h.parse().ok());
        self.blob_cache.clear();
        report
    }

    /// Ends a push the server refused. "Slow down" (429) is a wait, not a
    /// failure: what was pulled stands, what was uploaded is in the journal,
    /// and the next round goes on from there.
    fn held_back(
        &mut self,
        error: EngineError,
        mut report: RoundReport,
        state: &SyncState,
    ) -> Result<RoundReport, EngineError> {
        match error {
            EngineError::Client(ClientError::Rejected {
                status: 429,
                code,
                retry_after_secs,
            }) => {
                report.refusal = Some(Refusal {
                    status: 429,
                    code,
                    retry_after_secs,
                });
                Ok(self.cut_short(report, state))
            }
            error => Err(error),
        }
    }

    /// One sync round: resend pending, pull, merge, apply, pull commit,
    /// push, push commit (§7.4 round transaction revision).
    ///
    /// # Errors
    /// [`EngineError`] on transport, graph, manifest, crypto or planner
    /// failure, or [`EngineError::Rollback`] when the pinned head is gone.
    pub async fn sync_round(&mut self) -> Result<RoundReport, EngineError> {
        self.written.clear();
        let mut report = self.round().await?;
        report.written = std::mem::take(&mut self.written);
        Ok(report)
    }

    /// Whether anything here is still to be sent: a file that differs from the
    /// last synced list, other than as the last round had to leave it, or a
    /// manifest not yet published. Asks the disk (size and time, reading only
    /// files that changed), never the server, and writes nothing.
    ///
    /// # Errors
    /// The saved state or the folder cannot be read.
    pub async fn has_unsent(&mut self) -> Result<bool, EngineError> {
        if self.read_only {
            return Ok(false);
        }
        let mut state = self.load_state().await?;
        let journal = self.load_journal().await?;
        if journal.sealed_manifest.is_some() {
            return Ok(true);
        }
        replay_commits(&journal, &mut state);
        let (local, _, _) = self
            .scan_local(&state.local_index, state.last_scan_ms)
            .await?;
        let synced = state
            .snapshot
            .keys()
            .filter(|path| is_synced(path) && VaultPath::new(path.as_str()).is_ok());
        Ok(local.keys().chain(synced).any(|path| {
            let here = local.get(path).map_or("", |file| file.hash.as_str());
            let sent = state
                .snapshot
                .get(path)
                .map_or("", |entry| entry.h.as_str());
            here != sent && state.refused.get(path).is_none_or(|left| left != here)
        }))
    }

    /// [`Self::sync_round`] without what it wrote.
    // Reason: one round is one sequence; splitting it would scatter the
    // pull/apply/publish ordering the seal-once journal depends on.
    #[allow(clippy::too_many_lines)]
    async fn round(&mut self) -> Result<RoundReport, EngineError> {
        let mut report = RoundReport::default();
        self.blob_cache.clear();
        // What a Recover owes comes first. While it is not made, the round
        // only reads (§7.2).
        match self.change_key_after_recover().await {
            Ok(signed_out) => report.signed_out = signed_out,
            Err(error) => report.key_owed = Some(KeyOwed::of(&error)),
        }
        let waiting = self.session.recover.is_some();
        let mut state = self.load_state().await?;
        let mut journal = self.load_journal().await?;
        replay_commits(&journal, &mut state);
        // Records of a round cut short go into the saved base before anything is renamed:
        // replayed onto a base with the new spellings, they would add the old ones again.
        if !journal.committed_bases.is_empty() {
            self.save_state_and_compact(&state, &mut journal).await?;
        }
        let mut old_snapshot = state.snapshot.clone();
        let seen = self.load_seen().await?;
        // A state saved before the last row was kept has no row to check:
        // look for the pinned head itself, once.
        if seen.is_none()
            && state.cursor != "0"
            && let Some(head) = &state.head
        {
            self.verify_head(head).await?;
        }
        // The pull below checks the server's history before anything is
        // uploaded. A resend goes out first, so it asks on its own, and it
        // checks the key too: a server that went back and changed the key
        // again counts the same epoch for another one, and would store a
        // manifest nobody can open.
        if journal.sealed_manifest.is_some() && !waiting {
            if let Some(seen) = &seen {
                self.verify_seen(seen).await?;
            }
            self.catch_up(&state.cursor, &state.roster).await?;
        }
        // Resend a sealed-but-unpublished manifest before anything else.
        if let Some(existing) = journal.sealed_manifest.clone().filter(|_| !waiting) {
            let key = sealed_key(self.session.vault_id, &existing);
            // FM2: missing/unreadable sealed bytes drop the pending
            // reference (republish fresh this round) instead of
            // failing every round.
            let sealed = match self.state_store.get(&key).await {
                Ok(Some(bytes)) => existing.parse::<BlobId>().ok().map(|id| (bytes, id)),
                _ => None,
            };
            // One sealed before the history this device is now on is dropped:
            // the server takes nothing under an old key.
            let sealed = sealed.filter(|(bytes, _)| {
                !parse_header(bytes).is_ok_and(|header| header.epoch < state.history)
            });
            if let Some((bytes, blob_id)) = sealed {
                let mut resend_graph = self.load_graph(&state).await?.unwrap_or_default();
                let node = self.decode_manifest(blob_id, &bytes).ok();
                // Since it was refused, this device may have taken in changes
                // it does not build on. Sent now, it would put the base back
                // to before them, and a later merge would add them again. So
                // one the server never took is dropped. Its changes were never
                // recorded as synced: this round sends them from the files, on
                // top of what was taken in, under a new id.
                let outdated = node.as_ref().is_some_and(|node| {
                    let behind = reachable_from(&resend_graph, &node.parents);
                    !state.synced.iter().all(|(id, _)| behind.contains(id))
                });
                let drop_it =
                    outdated && self.feed_has(&existing, &state.cursor).await == Some(false);
                if let Some(node) = node.filter(|_| !drop_it) {
                    resend_graph.insert(existing.clone(), node.clone());
                    // Refetch loop (design A, P4): parents fetched by id
                    // recompute the delta and fold; a 404 keeps the
                    // resend pending instead of a stored-base fallback.
                    let mut fetched_total = 0usize;
                    let resend_ready = loop {
                        match resent_delta(&resend_graph, &node) {
                            Ok(delta) => match fold(&resend_graph) {
                                Ok(folded) => break Some((delta, Some(folded))),
                                Err(crate::graph::GraphError::Cycle) => {
                                    break Some((delta, None));
                                }
                                Err(
                                    error @ (crate::graph::GraphError::MissingParent(_)
                                    | crate::graph::GraphError::NeedsRefetch(_)),
                                ) => {
                                    match self
                                        .refetch_for_error(
                                            "resend-fold",
                                            &mut state,
                                            &mut resend_graph,
                                            error,
                                        )
                                        .await?
                                    {
                                        RefetchOutcome::Fetched(0) => {
                                            return Err(EngineError::BadState);
                                        }
                                        RefetchOutcome::Fetched(n) => fetched_total += n,
                                        RefetchOutcome::Gap(_) => break None,
                                    }
                                }
                            },
                            Err(EngineError::Graph(
                                error @ (crate::graph::GraphError::MissingParent(_)
                                | crate::graph::GraphError::NeedsRefetch(_)),
                            )) => {
                                match self
                                    .refetch_for_error(
                                        "resend-delta",
                                        &mut state,
                                        &mut resend_graph,
                                        error,
                                    )
                                    .await?
                                {
                                    RefetchOutcome::Fetched(0) => {
                                        return Err(EngineError::BadState);
                                    }
                                    RefetchOutcome::Fetched(n) => fetched_total += n,
                                    RefetchOutcome::Gap(_) => break None,
                                }
                            }
                            Err(error) => return Err(error),
                        }
                    };
                    if fetched_total > 0 {
                        self.save_state(&state).await?;
                    }
                    if let Some(((resent_upserts, resent_deletes), resent_fold)) = resend_ready {
                        match self.signed_put(blob_id, &bytes).await {
                            Ok(()) => {
                                journal.sealed_manifest = None;
                                state.head = Some(existing.clone());
                                state.synced = vec![(existing.clone(), hex_encode(&node.hash))];
                                apply_resent_delta(
                                    &mut state.snapshot,
                                    &resent_upserts,
                                    &resent_deletes,
                                    &journal.sealed_keep,
                                );
                                if !state.manifest_ids.contains(&existing) {
                                    state.manifest_ids.push(existing.clone());
                                }
                                match (&node.snapshot, resent_fold.as_ref()) {
                                    (Some(snapshot), _) => {
                                        state.roster = snapshot.roster.clone();
                                        state.since_snapshot = 0;
                                        state.epoch = state.epoch.max(node.epoch);
                                    }
                                    (None, Some(folded)) if folded.heads.len() == 1 => {
                                        state.roster = folded.roster.clone();
                                        state.since_snapshot = folded.since_snapshot;
                                        state.epoch = state.epoch.max(folded.epoch);
                                    }
                                    _ => {}
                                }
                                self.save_state_and_compact(&state, &mut journal).await?;
                                report.published = existing.parse().ok();
                            }
                            Err(error) => {
                                // FM7: transient refusals (429/5xx/transport)
                                // stay pending; permanent ones (403/413/…)
                                // surface instead of looping pending forever.
                                match &error {
                                    // Sealed before a device was removed and
                                    // never stored: publish it afresh.
                                    _ if is_stale_epoch(&error) => {
                                        journal.sealed_manifest = None;
                                    }
                                    EngineError::Client(ClientError::Rejected {
                                        status,
                                        code,
                                        retry_after_secs,
                                    }) if *status == 429 || (500..=599).contains(status) => {
                                        report.pending_push = true;
                                        report.refusal = Some(Refusal {
                                            status: *status,
                                            code: code.clone(),
                                            retry_after_secs: *retry_after_secs,
                                        });
                                    }
                                    EngineError::Client(ClientError::Rejected { .. }) => {
                                        return Err(error);
                                    }
                                    _ => {
                                        report.pending_push = true;
                                    }
                                }
                            }
                        }
                    } else {
                        // The server lacks a change this one builds on.
                        report.pending_push = true;
                        report.refusal = Some(Refusal {
                            status: 404,
                            code: "not_found".into(),
                            retry_after_secs: None,
                        });
                    }
                } else {
                    journal.sealed_manifest = None;
                }
            } else {
                journal.sealed_manifest = None;
            }
        }
        // Seed the rollback pin from the pairing anchor on first round.
        if state.head.is_none()
            && let Some(anchor) = self.session.head_manifest_id
        {
            state.head = Some(anchor.to_string());
        }
        let cursor0 = state.cursor.clone();
        let passed_over = self.passed_over();
        // Read again: a resend above may have moved it.
        let seen = self.load_seen().await?;
        let Pulled {
            again,
            mut graph,
            cursor: mut last_good_cursor,
            mut stopped,
            new_rows,
            sealed_acked,
            last,
            new_history,
            mut behind,
        } = self
            .pull_feed(
                &mut state,
                &cursor0,
                journal.sealed_manifest.as_deref(),
                seen.as_ref(),
                &passed_over,
            )
            .await?;
        self.raise_seen(last).await?;
        // Content the server did not have is not asked for again until
        // something new arrives.
        self.lost.clear();
        self.known_missing = if again {
            BTreeSet::new()
        } else {
            state.missing.values().cloned().collect()
        };
        // A removal started a new history: what was taken from the old one
        // stays in the notes, and is this device's to merge or send.
        if let Some(root) = &new_history {
            self.switch_history(&mut state, &graph, &behind, root)
                .await?;
            old_snapshot.clone_from(&state.snapshot);
        }
        report.pulled = new_rows;
        report.stopped_unknown_version = stopped;
        // FI4 lost-ack: the feed carried our sealed manifest, so its PUT
        // landed despite the refused/failed resend reply. Commit it now
        // (delta applied to the current base) before planning, so our
        // own manifest is never replanned as a foreign version.
        if sealed_acked && let Some(existing) = journal.sealed_manifest.clone() {
            let key = sealed_key(self.session.vault_id, &existing);
            if let Ok(Some(bytes)) = self.state_store.get(&key).await
                && let Ok(blob_id) = existing.parse::<BlobId>()
                && let Ok(node) = self.decode_manifest(blob_id, &bytes)
                // One of the history before a removal is left behind with it.
                && node.epoch >= state.history
                && let Ok((upserts, deletes)) = resent_delta(&graph, &node)
            {
                apply_resent_delta(
                    &mut state.snapshot,
                    &upserts,
                    &deletes,
                    &journal.sealed_keep,
                );
                state.head = Some(existing.clone());
                state.synced = vec![(existing.clone(), hex_encode(&node.hash))];
                journal.sealed_manifest = None;
                report.published = existing.parse().ok();
                old_snapshot = state.snapshot.clone();
            }
        }
        // Fold with refetch (design A, P4/I3): an absent parent or an
        // unsettled frontier fetches by id and refolds; fetched ids are
        // persisted once after the loop (batched saves), and the walk is
        // capped per round — past the cap it falls into the gap rule
        // (cursor reset refold), never an unbounded refetch loop. A 404
        // repulls from `since=0` once WITHOUT persisting cursor 0 (m2):
        // if the refold still cannot fill the gap the stored cursor
        // stays put and the next round retries from it.
        let mut gap_reset_done = false;
        let mut fetched_total = 0usize;
        let folded = loop {
            match fold(&graph) {
                Ok(folded) => break folded,
                Err(
                    error @ (crate::graph::GraphError::MissingParent(_)
                    | crate::graph::GraphError::NeedsRefetch(_)),
                ) => {
                    let outcome = if fetched_total > REFETCH_WALK_CAP {
                        RefetchOutcome::Gap(None)
                    } else {
                        self.refetch_for_error("fold", &mut state, &mut graph, error)
                            .await?
                    };
                    match outcome {
                        RefetchOutcome::Fetched(0) => {
                            if fetched_total > 0 {
                                self.save_state(&state).await?;
                            }
                            return Err(EngineError::BadState);
                        }
                        RefetchOutcome::Fetched(n) => fetched_total += n,
                        RefetchOutcome::Gap(id) => {
                            if gap_reset_done {
                                // Still not there after the whole feed: that
                                // change and what is built on it are left out.
                                if let Some(id) = id {
                                    leave_out(id, &mut state, &mut graph);
                                    continue;
                                }
                                if fetched_total > 0 {
                                    self.save_state(&state).await?;
                                }
                                return Err(EngineError::BadState);
                            }
                            gap_reset_done = true;
                            let seen = self.load_seen().await?;
                            let again = self
                                .pull_feed(
                                    &mut state,
                                    "0",
                                    journal.sealed_manifest.as_deref(),
                                    seen.as_ref(),
                                    &passed_over,
                                )
                                .await?;
                            behind.extend(again.behind);
                            graph = again.graph;
                            last_good_cursor = again.cursor;
                            stopped = stopped || again.stopped;
                            report.pulled = again.new_rows;
                        }
                    }
                }
                Err(error) => return Err(error.into()),
            }
        };
        if fetched_total > 0 {
            self.save_state(&state).await?;
        }
        // RC1: when the pin falls behind a pruned snapshot it moves to
        // that snapshot instead of reporting rollback forever.
        if let Some(pin) = state.head.clone()
            && !graph.contains_key(&pin)
        {
            let reachable = reachable_from(&graph, &folded.heads);
            if reachable.contains(&pin) {
                let candidates: Vec<String> = graph
                    .iter()
                    .filter(|(id, node)| {
                        node.snapshot.is_some()
                            && reachable.contains(*id)
                            && reachable_from(&graph, std::slice::from_ref(*id)).contains(&pin)
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                let satisfying = candidates.iter().find(|candidate| {
                    !candidates.iter().any(|other| {
                        other != *candidate
                            && reachable_from(&graph, std::slice::from_ref(other))
                                .contains(candidate.as_str())
                    })
                });
                if let Some(snap_id) = satisfying.cloned() {
                    state.head = Some(snap_id);
                    self.save_state(&state).await?;
                }
            }
        }
        if let Some(pin) = &state.head
            && !reachable_from(&graph, &folded.heads).contains(pin)
        {
            // Reading ended at a change of a newer app, so the pin may be past it: this app
            // needs the update, and the server has not gone back.
            if stopped {
                report.stopped_unknown_version = true;
                return Ok(report);
            }
            return Err(EngineError::Rollback);
        }
        // A change this device's notes are built on is never left out: a server
        // that no longer gives it has gone back on what it showed.
        if state
            .synced
            .iter()
            .any(|(id, _)| state.skipped.contains(id))
        {
            return Err(EngineError::Rollback);
        }
        let remote = self.resolve_remote(&mut state, &mut graph, &folded).await?;
        report.conflicts.extend(remote.conflicts.iter().cloned());
        report.clashes.extend(remote.clashes.iter().cloned());
        self.listed.clone_from(&remote.roster);
        let remote_files: BTreeMap<String, ManifestEntry> = remote
            .files
            .iter()
            .filter(|(path, _)| is_synced(path) && VaultPath::new(path).is_ok())
            .map(|(p, e)| (p.clone(), e.clone()))
            .collect();
        let mut remote = ResolvedRemote {
            left_out: remote.left_out,
            files: remote_files,
            roster: remote.roster.clone(),
            texts: remote.texts.clone(),
            conflicts: Vec::new(),
            clashes: Vec::new(),
            their_sides: remote.their_sides.clone(),
        };
        // The merge of the heads as the heads alone make it (§7.4), before anything of this
        // disk goes in: what is published for a file this disk cannot write. With one head
        // that is the list as read, which the round has again when it sends.
        let merged = (folded.heads.len() > 1).then(|| (remote.files.clone(), remote.texts.clone()));
        let merged_left_out = remote.left_out.clone();
        // §7.2 "What cannot be read": where this device's copy is a version
        // the list names as left out, it is no base. Both texts are kept and
        // nothing is deleted. Remembered for what this round sends.
        let mut dropped: BTreeMap<String, String> = BTreeMap::new();
        for (path, named) in &remote.left_out {
            // The note may have another name since this device synced it: their id finds it.
            let theirs = remote.files.get(path);
            let renamed = theirs.and_then(|theirs| {
                state
                    .snapshot
                    .iter()
                    .find(|(_, base)| !base.n.is_disjoint(&theirs.n))
            });
            let Some((at, base)) = renamed.or_else(|| state.snapshot.get_key_value(path)) else {
                continue;
            };
            if named.contains(&base.h) && theirs.is_none_or(|e| e.h != base.h) {
                let at = at.clone();
                dropped.insert(at.clone(), base.h.clone());
                for list in [&mut state.snapshot, &mut old_snapshot] {
                    if let Some(entry) = list.get_mut(&at) {
                        entry.lose_text();
                    }
                }
            }
        }
        let (mut local, mut new_index, mut scan1_ms) = self
            .scan_local(&state.local_index, state.last_scan_ms)
            .await?;
        // One name is one name (sync-protocol section 4): the three lists are settled
        // before anything is matched by path. What is done on this disk is done first, so a
        // round cut short finds each file at its new name.
        // The host is asked which note each file is only where there is something to tell.
        let mut hosted = BTreeMap::new();
        let to_tell = local.len() != state.snapshot.len()
            || state.snapshot.iter().any(|(path, entry)| {
                local.get(path).is_none_or(|file| file.hash != entry.h)
                    || !entry.n.is_empty() && !entry.n.iter().any(|id| state.known.contains_key(id))
            });
        if to_tell {
            hosted = self.note_ids()?;
            let none = BTreeMap::new();
            if self
                .moved_since_scan(&state, &new_index, &hosted, &none)
                .await?
            {
                (local, new_index, scan1_ms) = self.scan_local(&new_index, scan1_ms).await?;
                let before = std::mem::replace(&mut hosted, self.note_ids()?);
                if self
                    .moved_since_scan(&state, &new_index, &hosted, &before)
                    .await?
                {
                    return Err(EngineError::Port(PortError::Io(
                        "a note moved while sync was reading the folder".into(),
                    )));
                }
            }
        }
        let here = local
            .iter()
            .map(|(path, file)| (path.as_str(), file.hash.as_str()))
            .collect();
        let mut mine = names::known_notes(
            &listed(&state.snapshot),
            &here,
            &listed(&remote.files),
            &state.known,
            &hosted,
        );
        let seen = descends(&graph, &folded.heads, &state.synced);
        let mut settled = names::settle(
            &listed(&state.snapshot),
            &listed_here(&local, &mine),
            &listed(&remote.files),
            names::Numbered::Ours,
            if seen {
                names::Ids::TellMoves
            } else {
                names::Ids::Carried
            },
        );
        // Mass-delete guard: a wiped or unmounted library must not sync
        // as "delete everything". It pauses before anything is applied
        // or sent, so the post-round Trash pass sees no diff either.
        if !self.allow_mass_delete {
            // A new spelling is no delete.
            let mut base = state.snapshot.clone();
            names::respell(&mut base, &settled.base);
            let mut here: BTreeMap<String, LocalFile> = local.clone();
            names::respell(&mut here, &settled.ours);
            let mut there = remote.files.clone();
            names::respell(&mut there, &settled.theirs);
            let outgoing = outgoing_deletes(&base, &here, &there);
            if let Some((deletes, base)) = mass_delete(&outgoing, &base, &here) {
                return Err(EngineError::MassDeletePaused { deletes, base });
            }
        }
        // A file that will not take its new name, and the one it would have been: both are
        // skipped, and nothing is written over either.
        let mut refused: Vec<String> = Vec::new();
        let mut links_moved = false;
        for path in &settled.ours_gone {
            let hash = local.get(path).map_or("", |f| f.hash.as_str());
            if let Err(reason) = self.remove_path(path, hash).await? {
                record_skip(
                    &mut report.skipped_dirty,
                    &mut report.skip_reasons,
                    path,
                    reason,
                );
                refused.push(path.clone());
                continue;
            }
            local.remove(path);
            new_index.remove(path);
            mine.remove(path);
        }
        let mut stuck_moves: BTreeSet<usize> = BTreeSet::new();
        let mut moved = false;
        for (from, to, of) in names::in_turn(&settled.ours, local.keys()) {
            let Some((was, is)) = settled.ours.get(of) else {
                continue;
            };
            if stuck_moves.contains(&of) {
                continue;
            }
            let hash = local.get(was).map_or("", |f| f.hash.as_str());
            // What a cut round left of the file it was writing, for its base, goes with it first.
            let record = journal
                .apply_intents
                .iter()
                .find(|i| !i.committed && i.path == from && i.hash == hash)
                .cloned();
            if let Some(record) = record {
                let moved = ApplyIntent {
                    path: to.clone(),
                    ..record
                };
                self.append_journal(&mut journal, JournalRecord::Intent(moved))
                    .await?;
            }
            if let Err(reason) = self.respell_file(&from, &to, hash).await {
                // With files already moved, what this round knows of the disk no longer
                // holds: it ends as a cut one does, and the next reads the folder afresh.
                if moved {
                    return Err(EngineError::Port(PortError::Io(
                        "a note could not take its new name".into(),
                    )));
                }
                // Told once, of the file that is here.
                record_skip(
                    &mut report.skipped_dirty,
                    &mut report.skip_reasons,
                    &from,
                    reason,
                );
                report.skipped_dirty.push(is.clone());
                refused.extend([was.clone(), is.clone()]);
                stuck_moves.insert(of);
            } else {
                moved = true;
                links_moved |= names::renumbered(&from, &to);
            }
        }
        settled.leave(&refused);
        // What the server still has of a note this round deletes, until it is sent.
        let kept_there: Vec<(String, ManifestEntry)> = settled
            .theirs_gone
            .iter()
            .filter_map(|path| Some((path.clone(), state.snapshot.get(path)?.clone())))
            .collect();
        let mut no_base: Vec<String> = Vec::new();
        for path in &settled.base_gone {
            old_snapshot.remove(path);
            no_base.extend(state.snapshot.remove(path).map(|entry| entry.h));
        }
        for path in &settled.theirs_gone {
            remote.files.remove(path);
            remote.texts.remove(path);
        }
        names::respell(&mut state.snapshot, &settled.base);
        names::respell(&mut old_snapshot, &settled.base);
        names::respell(&mut dropped, &settled.base);
        names::respell(&mut local, &settled.ours);
        names::respell(&mut mine, &settled.ours);
        names::respell(&mut new_index, &settled.ours);
        names::respell(&mut remote.files, &settled.theirs);
        names::respell(&mut remote.texts, &settled.theirs);
        names::respell(&mut remote.their_sides, &settled.theirs);
        names::respell(&mut remote.left_out, &settled.theirs);
        // Links followed a numbered file, before anything of this round was written: the
        // notes they are in have changed.
        if links_moved {
            (local, new_index, _) = self.scan_local(&new_index, scan1_ms).await?;
        }
        // Where this device's spelling won, the server still has theirs until this round's
        // change is published: a base saved before that keeps their spelling, or the next
        // round would read the rename as theirs and take it back.
        let unpublished: Vec<(String, String)> = settled
            .theirs
            .iter()
            .map(|(from, to)| (to.clone(), from.clone()))
            .collect();
        let as_sent = |base: &BTreeMap<String, ManifestEntry>| {
            let mut base = base.clone();
            names::respell(&mut base, &unpublished);
            base.extend(kept_there.iter().cloned());
            base
        };
        // The notes the synced list knows, to tell which of theirs are new.
        let synced_ids: BTreeSet<NoteId> = state
            .snapshot
            .values()
            .flat_map(|entry| entry.n.iter().copied())
            .collect();
        // The saved base takes the new spellings now, after the disk and before the first
        // record of this round, which is keyed the same: one name, one entry, however the
        // round is cut.
        if !settled.base.is_empty() || !settled.base_gone.is_empty() {
            let mut saved = state.clone();
            saved.snapshot = as_sent(&state.snapshot);
            self.save_state(&saved).await?;
        }
        let sent_names: BTreeMap<&str, &str> = unpublished
            .iter()
            .map(|(to, was)| (to.as_str(), was.as_str()))
            .collect();
        let sent_key = |path: &str| (*sent_names.get(path).unwrap_or(&path)).to_owned();
        // Planner inputs are hash-only; texts load on demand for paths
        // both sides changed, through the loader map filled below.
        let mut base_states: FileStates = BTreeMap::new();
        let mut ours_states: FileStates = BTreeMap::new();
        let mut theirs_states: FileStates = BTreeMap::new();
        let mut loader = MapTextLoader {
            texts: HashMap::new(),
        };
        for (path, entry) in state.snapshot.iter().filter(|(_, e)| !e.h.is_empty()) {
            base_states.insert(path.clone(), FileState::new(entry.h.clone()));
        }
        for (path, file) in &local {
            ours_states.insert(path.clone(), FileState::new(file.hash.clone()));
        }
        for (path, entry) in &remote.files {
            theirs_states.insert(path.clone(), FileState::new(entry.h.clone()));
            if let Some(text) = remote.texts.get(path) {
                loader.insert(Side::Theirs, path, text.clone());
            }
        }
        // Where the history was not seen, a base that shares no id with their file is no
        // ancestor of it: an edit made here is joined to theirs, never merged into it unsaid.
        if !seen {
            for (path, base) in &state.snapshot {
                if let (Some(theirs), Some(ours)) = (remote.files.get(path), local.get(path))
                    && !base.n.is_empty()
                    && !theirs.n.is_empty()
                    && base.n.is_disjoint(&theirs.n)
                    && ours.hash != base.h
                    && theirs.h != base.h
                {
                    base_states.remove(path);
                }
            }
        }
        for path in &refused {
            base_states.remove(path);
            ours_states.remove(path);
            theirs_states.remove(path);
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
            // Ours may be absent (local delete vs remote edit): no ours
            // text loads then — the planner decides from the hashes.
            match self.local_bytes(path).await {
                Ok(ours_bytes) => {
                    if let Some(text) = planner_text(path, ours_bytes) {
                        loader.insert(Side::Ours, path, text);
                    }
                }
                Err(EngineError::Port(PortError::NotFound(_))) => {}
                Err(error) => return Err(error),
            }
            // Base text (RC2): stored copy checked against its entry
            // hash; a missing/mismatched copy is refetched by blob id
            // (hash-verified) — never invented text.
            let base_entry = state
                .snapshot
                .get(path)
                .filter(|e| !e.h.is_empty() && base_states.contains_key(path))
                .cloned();
            let mut have_base = false;
            if let Some(entry) = &base_entry {
                if let Some(bytes) = self.base_text(&entry.h).await? {
                    if let Ok(text) = String::from_utf8(bytes) {
                        loader.insert(Side::Base, path, text);
                        have_base = true;
                    }
                } else {
                    match self.fetch_entry_text(path, entry).await {
                        Ok(bytes) => {
                            if let Ok(text) = String::from_utf8(bytes) {
                                loader.insert(Side::Base, path, text);
                                have_base = true;
                            }
                        }
                        Err(
                            EngineError::BadState
                            | EngineError::BlobHashMismatch { .. }
                            | EngineError::MissingContent { .. },
                        ) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            if !have_base
                && base_entry.is_some()
                && crate::strategy::classify(path) == crate::strategy::MergeStrategy::Markdown3Way
            {
                // Lost base text: never merge against invented text — drop
                // theirs from the loader so the planner keeps both (§7.4).
                loader.texts.remove(&(Side::Theirs, path.clone()));
            }
            if !loader.texts.contains_key(&(Side::Theirs, path.clone()))
                && let Some(entry) = remote.files.get(path)
                && !entry.b.is_empty()
            {
                // Unknown-version / bad-entry fetches leave theirs
                // unloaded: apply skips the path whole (RC7) instead of
                // aborting the round here. Transport failures abort.
                match self.fetch_entry_text(path, entry).await {
                    Ok(bytes) => {
                        if let Some(text) = planner_text(path, bytes) {
                            loader.insert(Side::Theirs, path, text);
                        }
                    }
                    Err(
                        EngineError::BadState
                        | EngineError::BlobHashMismatch { .. }
                        | EngineError::MissingContent { .. }
                        | EngineError::Crypto(delu_crypt::Error::UnknownVersion(_)),
                    ) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let their_device = folded
            .heads
            .first()
            .and_then(|head| {
                graph
                    .get(head)
                    .and_then(|node| {
                        node.snapshot
                            .as_ref()
                            .map(|s| s.device_name.clone())
                            .or_else(|| node.delta.as_ref().map(|d| d.device_name.clone()))
                    })
                    .filter(|name| !name.is_empty())
                    .or_else(|| Some(head.clone()))
            })
            .unwrap_or_default();
        let today = self.today();
        let names = PlannerNames {
            our_device: &self.config.device_name,
            their_device: &their_device,
            date: &today,
        };
        let plans = plan_paths(&base_states, &ours_states, &theirs_states, &names, &loader)?;
        // The other side of every clash this round, whole: head-merge
        // resolutions recorded theirs in `remote`; the pull loader's
        // theirs wins where it loaded (it is the final remote text).
        let mut their_sides = remote.their_sides.clone();
        for plan in &plans {
            if !plan.clash_spans.is_empty()
                && let Some(text) = loader.texts.get(&(Side::Theirs, plan.path.clone()))
            {
                their_sides.insert(plan.path.clone(), (their_device.clone(), text.clone()));
            }
        }
        report.their_device = their_device.clone();
        // No header precheck (RC7): an unknown data version is met when
        // the path is fetched at apply time — the path is skipped whole
        // (previous base kept), the push stops, the rest commits.
        // The heads folded are recorded before anything of them reaches the
        // base, so a round cut short leaves no base that a new history is
        // taken to have seen.
        let synced = named_heads(&graph, &folded.heads);
        if state.synced != synced {
            state.synced.clone_from(&synced);
            self.append_journal(&mut journal, JournalRecord::Synced { heads: synced })
                .await?;
        }
        let mut working = old_snapshot.clone();
        for path in old_snapshot.keys() {
            if !remote.files.contains_key(path) && !local.contains_key(path) {
                working.remove(path);
            }
        }
        // RC3: intents whose path needs no plan this round are committed
        // or dropped at once — never carried across a round. A commit
        // requires the exact recorded remote entry and the file (and
        // copy) already holding the intended result. State is saved
        // before the intent is cleared, so a kill in between re-commits
        // idempotently next round; the journal clear is batched after.
        {
            let planned: BTreeSet<&str> = plans.iter().map(|plan| plan.path.as_str()).collect();
            let pending: Vec<ApplyIntent> = journal
                .apply_intents
                .iter()
                .filter(|intent| !planned.contains(intent.path.as_str()))
                .cloned()
                .collect();
            let mut resolved_any = false;
            for intent in &pending {
                let file_done = if intent.hash.is_empty() {
                    !local.contains_key(&intent.path)
                } else {
                    local
                        .get(&intent.path)
                        .is_some_and(|file| file.hash == intent.hash)
                };
                let copy_done = match &intent.copy_path {
                    None => true,
                    Some(copy) => match &intent.copy_hash {
                        Some(hash) => local.get(copy).is_some_and(|file| file.hash == *hash),
                        None => local.contains_key(copy),
                    },
                };
                if !(entries_match(intent.remote.as_ref(), remote.files.get(&intent.path))
                    && file_done
                    && copy_done)
                {
                    continue;
                }
                let committed = match &intent.remote {
                    Some(entry) => {
                        let entry = entry.clone();
                        self.commit_remote_base(&mut working, &intent.path, &entry, &remote)
                            .await
                    }
                    None => {
                        if let Some(old) = working.remove(&intent.path) {
                            self.delete_base_text_unref(&old.h, &working, None).await
                        } else {
                            Ok(())
                        }
                    }
                };
                match committed {
                    Ok(()) => {
                        // Commit record first (RC6 journal): kill safety
                        // rides on intent+commit until the batched save.
                        self.append_journal(
                            &mut journal,
                            JournalRecord::Commit {
                                path: sent_key(&intent.path),
                                entry: intent.remote.clone(),
                            },
                        )
                        .await?;
                        resolved_any = true;
                    }
                    Err(
                        EngineError::BadState
                        | EngineError::BlobHashMismatch { .. }
                        | EngineError::MissingContent { .. },
                    ) => {}
                    Err(error) => return Err(error),
                }
            }
            if resolved_any {
                state.snapshot = as_sent(&working);
                self.save_state_and_compact(&state, &mut journal).await?;
            }
            // Drop every remaining no-plan intent (remote moved, file
            // differs, or uncommittable): the planner or the equal-path
            // rule owns the path from here.
            for intent in &pending {
                if journal
                    .apply_intents
                    .iter()
                    .any(|i| i.path == intent.path && !i.committed)
                {
                    self.append_journal(
                        &mut journal,
                        JournalRecord::DropIntent {
                            path: intent.path.clone(),
                        },
                    )
                    .await?;
                }
            }
        }
        let mut commits_since_save = 0usize;
        let mut arriving = FileProgress {
            done: 0,
            total: plans
                .iter()
                .filter(|plan| !matches!(plan.action, PlannedAction::KeepOurs))
                .count(),
        };
        for plan in &plans {
            let copy_path = match &plan.action {
                PlannedAction::ConflictCopy { copy_path, .. }
                | PlannedAction::SetAside { copy_path } => Some(copy_path.clone()),
                _ => None,
            };
            if let Some(kind) = plan.conflict
                && !report
                    .conflicts
                    .iter()
                    .any(|c| c.path == plan.path && c.kind == kind)
            {
                report.conflicts.push(ConflictRecord {
                    path: plan.path.clone(),
                    kind,
                    copy_path: copy_path.clone(),
                });
            }
            let resulting_hash = match &plan.action {
                PlannedAction::TakeTheirs | PlannedAction::SetAside { .. } => remote
                    .files
                    .get(&plan.path)
                    .map_or_else(String::new, |e| e.h.clone()),
                PlannedAction::Merged(text)
                | PlannedAction::ConflictCopy {
                    merged_text: Some(text),
                    ..
                } => content_hash(text.as_bytes()).to_string(),
                _ => local
                    .get(&plan.path)
                    .map_or_else(String::new, |f| f.hash.clone()),
            };
            let existing_intent = journal
                .apply_intents
                .iter()
                .find(|i| i.path == plan.path)
                .cloned();
            let path_done = existing_intent.as_ref().is_some_and(|intent| {
                if intent.hash.is_empty() {
                    !local.contains_key(&plan.path)
                } else {
                    local.get(&plan.path).is_some_and(|f| f.hash == intent.hash)
                }
            });
            let copy_done =
                existing_intent
                    .as_ref()
                    .is_some_and(|intent| match &intent.copy_path {
                        None => true,
                        Some(copy) => {
                            let copy_entry = remote
                                .files
                                .get(copy)
                                .or_else(|| remote.files.get(&plan.path));
                            local.get(copy).is_some_and(|f| {
                                // Recorded copy hash decides when present
                                // (RC3); legacy intents fall back to the
                                // current remote copy/note entry.
                                match &intent.copy_hash {
                                    Some(ch) => f.hash == *ch,
                                    None => {
                                        copy_entry.is_some_and(|e| e.h == f.hash || e.b.is_empty())
                                    }
                                }
                            })
                        }
                    });
            // RC3: an intent is honoured only against the exact remote
            // entry it was written for, with the file (and copy) still
            // holding its recorded result. The replanned resulting
            // hash may legitimately differ once `ours` already holds
            // the applied result (reapplying would double a conflict);
            // a moved remote entry or a changed file drops the intent
            // and the path replans (n3).
            let remote_match = existing_intent.as_ref().is_some_and(|intent| {
                entries_match(intent.remote.as_ref(), remote.files.get(&plan.path))
            });
            // FC4: honouring any part of an intent requires its shape to
            // match the plan — copy presence and resulting hash. The
            // hash may differ only when the file already holds the
            // intent's recorded result (path_done), which is the
            // kill-after-write resume case; a stale no-copy intent must
            // never suppress a fresh keep-both copy (X15).
            let shape_matches = existing_intent.as_ref().is_some_and(|intent| {
                intent.copy_path.is_some() == copy_path.is_some()
                    && (intent.hash == resulting_hash || path_done)
            });
            let resumed = shape_matches && path_done && copy_done && remote_match;
            // The copy alone is reusable only when the intent recorded
            // a copy path, that copy still verifies, the shape matches,
            // and the remote entry is unchanged — even if the note
            // write itself was killed (rewriting it under a fresh
            // counter name would double the copy).
            let copy_reused = shape_matches
                && copy_done
                && remote_match
                && existing_intent
                    .as_ref()
                    .is_some_and(|intent| intent.copy_path.is_some());
            // A copy already written pre-crash is reused as-is (revision 2):
            // the planner's fresh copy name must not mint a second copy.
            // Only a verified intent reuses its copy path.
            let copy_path = if copy_reused {
                existing_intent.and_then(|i| i.copy_path).or(copy_path)
            } else {
                copy_path
            };
            let writes = !matches!(plan.action, PlannedAction::KeepOurs);
            if writes {
                self.tell(arriving);
                arriving.done += 1;
            }
            if !resumed && writes {
                // What the copy will hold: this device's note set aside,
                // else the other side's.
                let copy_hash = if matches!(plan.action, PlannedAction::SetAside { .. }) {
                    local.get(&plan.path).map(|f| f.hash.clone())
                } else {
                    copy_path.as_ref().and_then(|cp| {
                        remote
                            .files
                            .get(cp)
                            .or_else(|| remote.files.get(&plan.path))
                            .map(|e| e.h.clone())
                    })
                };
                self.append_journal(
                    &mut journal,
                    JournalRecord::Intent(ApplyIntent {
                        path: plan.path.clone(),
                        hash: resulting_hash.clone(),
                        copy_path: copy_path.clone(),
                        remote: remote.files.get(&plan.path).cloned(),
                        copy_hash,
                        committed: false,
                    }),
                )
                .await?;
                let skipped_before = report.skipped_dirty.len();
                let reasons_before = report.skip_reasons.len();
                self.apply_plan(
                    plan,
                    &local,
                    &remote,
                    &mut report.skipped_dirty,
                    &mut report.skip_reasons,
                    &mut report.stopped_unknown_version,
                    copy_reused,
                    &mut report.clashes,
                    &their_sides,
                )
                .await?;
                if report.skipped_dirty.len() > skipped_before {
                    // I/O-refused applies keep their intent (FI5): the
                    // retry reuses a landed copy instead of minting a
                    // second one. Other refusals drop it and replan.
                    let io_skip = report.skip_reasons[reasons_before..].iter().any(|r| {
                        matches!(
                            r.reason,
                            SkipReason::UnwritablePath | SkipReason::NameNotAllowed
                        )
                    });
                    if !io_skip {
                        self.append_journal(
                            &mut journal,
                            JournalRecord::DropIntent {
                                path: plan.path.clone(),
                            },
                        )
                        .await?;
                    }
                    continue;
                }
            }
            // Per-path pull commit (RC2): base advances only here, only
            // to a published/applied entry's own bytes.
            match &plan.action {
                PlannedAction::TakeTheirs | PlannedAction::SetAside { .. } => {
                    if let Some(entry) = remote.files.get(&plan.path).cloned() {
                        self.commit_remote_base(&mut working, &plan.path, &entry, &remote)
                            .await?;
                    } else if let Some(old) = working.remove(&plan.path) {
                        report.remote_deletes.push(plan.path.clone());
                        self.delete_base_text_unref(&old.h, &working, None).await?;
                    }
                }
                PlannedAction::Merged(_) | PlannedAction::ConflictCopy { .. } => {
                    // Merged/conflicted note: remote entry and remote
                    // text become the base, so the applied result reads
                    // as a local change next round (never re-conflicts).
                    if let Some(entry) = remote.files.get(&plan.path).cloned() {
                        self.commit_remote_base(&mut working, &plan.path, &entry, &remote)
                            .await?;
                    }
                    if let Some(copy) = &copy_path
                        && let Some(old) = working.remove(copy)
                    {
                        // No base entry for a conflict copy until a
                        // manifest carries it.
                        self.delete_base_text_unref(&old.h, &working, None).await?;
                    }
                }
                PlannedAction::KeepOurs => {}
            }
            // Per-path commit record (RC6 journal); the full state is
            // saved per batch of 64 applied paths (decision 1), with
            // kill safety between saves riding on intent+commit records.
            if journal.apply_intents.iter().any(|i| i.path == plan.path) {
                if shape_matches || writes {
                    self.append_journal(
                        &mut journal,
                        JournalRecord::Commit {
                            path: sent_key(&plan.path),
                            entry: working.get(&plan.path).cloned(),
                        },
                    )
                    .await?;
                    // A commit under the server's spelling leaves the intent under ours: a
                    // later round must not take it for a write it never recorded.
                    if sent_key(&plan.path) != plan.path {
                        self.append_journal(
                            &mut journal,
                            JournalRecord::DropIntent {
                                path: plan.path.clone(),
                            },
                        )
                        .await?;
                    }
                    commits_since_save += 1;
                    if commits_since_save >= 64 {
                        state.snapshot = as_sent(&working);
                        self.save_state_and_compact(&state, &mut journal).await?;
                        commits_since_save = 0;
                    }
                } else {
                    // Shape-mismatched stale intent (FC4): drop it whole.
                    self.append_journal(
                        &mut journal,
                        JournalRecord::DropIntent {
                            path: plan.path.clone(),
                        },
                    )
                    .await?;
                }
            }
        }
        if arriving.total > 0 {
            self.tell(arriving);
        }
        // RC2/RI1: a path whose local hash equals the remote entry gets
        // the remote entry as its base, plan or no plan (the planner
        // emits nothing for ours == theirs, e.g. a joining device whose
        // files already match). Base text from the local bytes, which
        // hash to the entry by construction here.
        {
            for (path, entry) in &remote.files {
                if report.skipped_dirty.iter().any(|p| p == path) {
                    continue;
                }
                let Some(file) = local.get(path) else {
                    continue;
                };
                if file.hash != entry.h {
                    continue;
                }
                // FI2: a base entry enters the base together with its
                // text, so an already-equal entry needs neither the
                // vault read nor the base-text compare — idle rounds
                // read nothing for equal paths.
                if working
                    .get(path)
                    .is_some_and(|old| old.h == entry.h && old.sz == entry.sz && old.b == entry.b)
                {
                    continue;
                }
                // FM10: a file removed between scan and this read skips
                // the path dirty instead of failing the round.
                let note_bytes = if crate::strategy::classify(path)
                    == crate::strategy::MergeStrategy::Markdown3Way
                {
                    match self.local_bytes(path).await {
                        Ok(bytes) => Some(bytes),
                        Err(EngineError::Port(PortError::NotFound(_))) => {
                            record_skip(
                                &mut report.skipped_dirty,
                                &mut report.skip_reasons,
                                path,
                                SkipReason::ChangedDuringRound,
                            );
                            continue;
                        }
                        Err(error) => return Err(error),
                    }
                } else {
                    None
                };
                if let Some(old) = working.get(path)
                    && old.h != entry.h
                {
                    let old_hash = old.h.clone();
                    self.delete_base_text_unref(&old_hash, &working, Some(path))
                        .await?;
                }
                working.insert(path.clone(), entry.clone());
                if let Some(bytes) = &note_bytes {
                    self.store_base_text(&entry.h, bytes).await?;
                }
                self.evict_entry(entry);
            }
        }
        let (post_local, post_index, scan2_ms) = self.scan_local(&new_index, scan1_ms).await?;
        let pull_snapshot = working;
        let skipped: BTreeSet<String> = report.skipped_dirty.iter().cloned().collect();
        // Prune sealed manifests behind a snapshot satisfying design-A
        // rules 1-3 (dominance, parent closure, pin) over the folded
        // graph, counting the journaled sealed manifest as stored.
        // The drop set is every stored strict ancestor of K, all or
        // nothing; the pin move rides in the pull-commit save below.
        let prune_stalled;
        {
            let pending_node: Option<(String, GraphManifest)> = match &journal.sealed_manifest {
                Some(pid) => {
                    let key = sealed_key(self.session.vault_id, pid);
                    match self.state_store.get(&key).await {
                        Ok(Some(bytes)) => pid.parse::<BlobId>().ok().and_then(|blob_id| {
                            self.decode_manifest(blob_id, &bytes)
                                .ok()
                                .map(|node| (pid.clone(), node))
                        }),
                        _ => None,
                    }
                }
                None => None,
            };
            let mut owned_graph;
            let stored: &BTreeMap<String, GraphManifest> = if let Some((pid, pnode)) = &pending_node
            {
                owned_graph = graph.clone();
                owned_graph.insert(pid.clone(), pnode.clone());
                &owned_graph
            } else {
                &graph
            };
            let mut stored_ids: BTreeSet<String> = state.manifest_ids.iter().cloned().collect();
            if let Some((pid, _)) = &pending_node {
                stored_ids.insert(pid.clone());
            }
            // Child map built once (C1): per-candidate ancestor walks
            // plus forward descendant walks cost O(snapshots x n), not
            // one reachable set per stored node.
            let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
            for (id, node) in stored {
                for parent in &node.parents {
                    if stored.contains_key(parent) {
                        children
                            .entry(parent.as_str())
                            .or_default()
                            .push(id.as_str());
                    }
                }
            }
            let mut best: Option<(usize, String, Vec<String>)> = None;
            for (cand_id, cand_node) in stored {
                if cand_node.snapshot.is_none() {
                    continue;
                }
                let reach_k = reachable_from(stored, std::slice::from_ref(cand_id));
                let drop_ids: Vec<String> = stored_ids
                    .iter()
                    .filter(|id| reach_k.contains(*id) && *id != cand_id)
                    .cloned()
                    .collect();
                let drop_set: BTreeSet<&str> = drop_ids.iter().map(String::as_str).collect();
                // Rule 1 (dominance): every stored node is K, dropped
                // (ancestor of K), or a descendant of K (forward walk).
                let mut desc: BTreeSet<&str> = BTreeSet::new();
                let mut stack: Vec<&str> = vec![cand_id.as_str()];
                while let Some(id) = stack.pop() {
                    if desc.insert(id)
                        && let Some(ch) = children.get(id)
                    {
                        stack.extend(ch.iter().copied());
                    }
                }
                let dominates = stored
                    .keys()
                    .all(|id| reach_k.contains(id) || desc.contains(id.as_str()));
                if !dominates {
                    continue;
                }
                // Rule 2 (parent closure): no kept node other than K
                // names a dropped id as a parent.
                let closure_ok = stored.iter().all(|(id, node)| {
                    drop_set.contains(id.as_str())
                        || id == cand_id
                        || node.parents.iter().all(|p| !drop_set.contains(p.as_str()))
                });
                if !closure_ok {
                    continue;
                }
                // Rule 3 (pin): kept, or a strict ancestor of K by name
                // (moves to K in this save).
                let pin_ok = match &state.head {
                    None => true,
                    Some(pin) => {
                        stored.contains_key(pin) && !drop_set.contains(pin.as_str())
                            || (reach_k.contains(pin) && pin != cand_id)
                    }
                };
                if !pin_ok {
                    continue;
                }
                let key = (reach_k.len(), cand_id.clone());
                if best
                    .as_ref()
                    .is_none_or(|(len, id, _)| key > (*len, id.clone()))
                {
                    best = Some((key.0, key.1, drop_ids));
                }
            }
            // Stall (I2): only when the stored set stays past the window
            // bound (newest snapshot + 100 deltas + fork slack) even
            // after this prune — ordinary fork merges above a pruned
            // window stay deltas. What is left counts, not whether
            // anything went: two snapshots close together (creation and
            // the one naming a joined device) let a prune drop one old
            // manifest and leave all the rest.
            let dropped = best.as_ref().map_or(0, |(_, _, drop_ids)| drop_ids.len());
            prune_stalled = folded.heads.len() > 1
                && stored_ids.len().saturating_sub(dropped) > SNAPSHOT_AFTER_DELTAS + 32;
            if let Some((_, snap_id, drop_ids)) = best {
                let drop_set: BTreeSet<&str> = drop_ids.iter().map(String::as_str).collect();
                let pin_moves = match &state.head {
                    Some(pin) => {
                        drop_set.contains(pin.as_str())
                            || (!stored.contains_key(pin)
                                && reachable_from(stored, std::slice::from_ref(&snap_id))
                                    .contains(pin))
                    }
                    None => false,
                };
                for id in &drop_ids {
                    self.state_store
                        .delete(&sealed_key(self.session.vault_id, id))
                        .await?;
                }
                state.manifest_ids.retain(|id| !drop_ids.contains(id));
                if pin_moves {
                    state.head = Some(snap_id);
                }
            }
        }
        state.cursor = last_good_cursor;
        if folded.heads.len() == 1 {
            state.head = folded.heads.first().cloned();
            // A skipped path still holds older content than the head.
            if report.skipped_dirty.is_empty() && !stopped && !report.stopped_unknown_version {
                state.applied.clone_from(&state.head);
            }
        }
        // A file the disk holds under another spelling is not one that changed.
        let mut held_names: Option<BTreeSet<String>> = None;
        for skip in &mut report.skip_reasons {
            if skip.reason == SkipReason::ChangedDuringRound && !local.contains_key(&skip.path) {
                let held = held_names
                    .get_or_insert_with(|| local.keys().map(|path| names::fold(path)).collect());
                if held.contains(&names::fold(&skip.path)) {
                    skip.reason = SkipReason::NameTaken;
                }
            }
        }
        // A note that has just arrived, or has just been given its id, is tied at once, so that
        // renaming it before the next round is a rename.
        if !self.written.is_empty() {
            hosted = self.note_ids()?;
        }
        tie(&mut state.known, &pull_snapshot, &hosted, &post_local);
        state.snapshot = as_sent(&pull_snapshot);
        state.roster = remote.roster.clone();
        state.epoch = state.epoch.max(folded.epoch);
        state.since_snapshot = folded.since_snapshot;
        state.refused = report
            .skip_reasons
            .iter()
            .filter(|skip| {
                matches!(
                    skip.reason,
                    SkipReason::BadEntry
                        | SkipReason::HistoryRefused
                        | SkipReason::UnwritablePath
                        | SkipReason::NameNotAllowed
                )
            })
            .map(|skip| {
                let here = post_local.get(&skip.path);
                let here = here.map_or_else(String::new, |file| file.hash.clone());
                (skip.path.clone(), here)
            })
            .collect();
        state.local_index = post_index.clone();
        state.last_scan_ms = scan2_ms;
        self.save_state_and_compact(&state, &mut journal).await?;
        // Only now that no saved base names them: a restore before this reads
        // them.
        for hash in dropped.values().chain(&no_base) {
            self.delete_base_text_unref(hash, &state.snapshot, None)
                .await?;
        }
        // The cursor is past them now; a try cut short before this reads them
        // again, from here.
        self.forget_copies(&behind).await?;
        if stopped
            || report.stopped_unknown_version
            || report.pending_push
            || self.read_only
            || waiting
        {
            if self.take_notes(&mut state, &mut report, again) {
                self.save_state(&state).await?;
            }
            report.head = state.head.as_ref().and_then(|h| h.parse().ok());
            self.blob_cache.clear();
            return Ok(report);
        }
        // Push (RC5): the delta is always the diff between the snapshot
        // a reader computes without this manifest (the entry-merge of
        // the folded heads, parents in id order) and the snapshot this
        // round publishes (resolved remote plus local uploads) — one
        // code path for one or many parents. Skipped paths are excluded
        // from the delta: readers keep the entry-merge entry there,
        // while this device's base keeps the previous entry (RC2).
        let reader_base_all = loop {
            match crate::graph::entry_merge_snapshot(&graph, &folded.heads) {
                Ok(map) => break map,
                Err(
                    error @ (crate::graph::GraphError::MissingParent(_)
                    | crate::graph::GraphError::NeedsRefetch(_)),
                ) => {
                    match self
                        .refetch_for_error("push", &mut state, &mut graph, error)
                        .await?
                    {
                        // m3/m4: Fetched(0) is no progress (BadState, not
                        // a spin); a Gap here is unreachable in practice
                        // because the fold site settled this ancestry.
                        RefetchOutcome::Fetched(0) | RefetchOutcome::Gap(_) => {
                            return Err(EngineError::BadState);
                        }
                        RefetchOutcome::Fetched(_) => {}
                    }
                }
                Err(error) => return Err(error.into()),
            }
        };
        let reader_base: BTreeMap<String, ManifestEntry> = reader_base_all
            .into_iter()
            .filter(|(path, _)| is_synced(path) && VaultPath::new(path).is_ok())
            .collect();
        let (merged_files, merged_texts) = match merged {
            Some((files, texts)) => (files, texts),
            None => (reader_base.clone(), BTreeMap::new()),
        };
        let mut intended = merged_files.clone();
        let mut push_skips: Vec<String> = Vec::new();
        for (path, entry) in &remote.files {
            intended.insert(path.clone(), entry.clone());
        }
        let mut changed: BTreeMap<String, ManifestEntry> = BTreeMap::new();
        // By name: a folding disk may list what was skipped under its other spelling.
        let skipped_names: BTreeSet<String> =
            skipped.iter().map(|path| names::fold(path)).collect();
        let mut to_send: Vec<&String> = post_local
            .iter()
            .filter(|(path, file)| {
                (skipped_names.is_empty() || !skipped_names.contains(&names::fold(path)))
                    && !intended
                        .get(*path)
                        .is_some_and(|e| e.h == file.hash && !e.b.is_empty())
            })
            .map(|(path, _)| path)
            .collect();
        // The person's files first, so what they wrote does not wait for the app's own.
        to_send.sort_by_key(|path| is_own_file(path));
        // The first upload of a library is one round. After it, only so many of the app's
        // own files go in one.
        let mut deferred = false;
        if !reader_base.is_empty() {
            let mut own = 0;
            to_send.retain(|path| {
                if !is_own_file(path) {
                    return true;
                }
                own += 1;
                if own <= OWN_FILES_A_ROUND {
                    return true;
                }
                push_skips.push((*path).clone());
                deferred = true;
                false
            });
        }
        report.upload = (!to_send.is_empty()).then_some(FileProgress {
            done: 0,
            total: to_send.len(),
        });
        if let Some(upload) = report.upload {
            self.tell(upload);
        }
        for path in to_send {
            let bytes = match self.local_bytes(path).await {
                Ok(bytes) => bytes,
                Err(EngineError::Port(PortError::NotFound(_))) => {
                    record_skip(
                        &mut report.skipped_dirty,
                        &mut report.skip_reasons,
                        path,
                        SkipReason::ChangedDuringRound,
                    );
                    push_skips.push(path.clone());
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut entry = match self.upload_file(path, &bytes, &mut journal).await {
                Err(error) if is_stale_epoch(&error) => {
                    return Ok(self.cut_short(report, &state));
                }
                Err(error) => return self.held_back(error, report, &state),
                Ok(entry) => entry,
            };
            // The note this file is, and, where a new one of theirs is joined to it here,
            // that one too. A file that was not here when the round scanned, so one this
            // round brought back, is their note.
            entry.n = mine.get(path).cloned().unwrap_or_default();
            if let Some(theirs) = remote.files.get(path)
                && (!local.contains_key(path) || !theirs.n.iter().any(|id| synced_ids.contains(id)))
            {
                entry.n.extend(&theirs.n);
            }
            // No base text yet (RC2): it is stored only at the push
            // commit, after the manifest PUT succeeds.
            intended.insert(path.clone(), entry.clone());
            changed.insert(path.clone(), entry);
            if let Some(upload) = &mut report.upload {
                upload.done += 1;
                let upload = *upload;
                self.tell(upload);
            }
        }
        // A new spelling is published whole or not at all: it must never read as a delete, and
        // notes that trade names are held with every name they trade with. A folder's spelling
        // is one for all that is in it, or the next round takes it back.
        loop {
            let stuck: BTreeSet<String> = skipped
                .iter()
                .chain(&push_skips)
                .flat_map(|path| names::folders_of(path).map(|(folder, _)| folder))
                .collect();
            let held = push_skips.len();
            for (from, to) in settled.all() {
                let left = |path: &String| skipped.contains(path) || push_skips.contains(path);
                let in_stuck_folder = names::folders_of(from)
                    .zip(names::folders_of(to))
                    .any(|((folder, was), (_, is))| was != is && stuck.contains(&folder));
                if left(from) || left(to) || in_stuck_folder {
                    for path in [from, to] {
                        if !push_skips.contains(path) {
                            push_skips.push(path.clone());
                        }
                    }
                }
            }
            if push_skips.len() == held {
                break;
            }
        }
        let deleted: Vec<String> = intended
            .keys()
            .filter(|p| {
                !post_local.contains_key(*p)
                    && !skipped.contains(p.as_str())
                    && !push_skips.iter().any(|s| s == *p)
            })
            .cloned()
            .collect();
        for path in &deleted {
            intended.remove(path);
        }
        // A file left alone this round is published as the merge of the heads has it, so
        // nothing leaves the list because of this disk. This device's base keeps the entry it
        // had, and its next round merges what is here against the published one.
        let sent = as_sent(&pull_snapshot);
        let mut reader_intended = intended.clone();
        let mut pushed_snapshot = intended;
        let held: BTreeSet<&str> = skipped
            .iter()
            .chain(&push_skips)
            .map(String::as_str)
            .collect();
        for &path in &held {
            match merged_files.get(path) {
                Some(entry) => {
                    reader_intended.insert(path.to_string(), entry.clone());
                }
                None => {
                    reader_intended.remove(path);
                }
            }
            match sent.get(path) {
                Some(entry) => {
                    pushed_snapshot.insert(path.to_string(), entry.clone());
                }
                None => {
                    pushed_snapshot.remove(path);
                }
            }
        }
        // A text the merge made, for a file that was not written and so not sent above.
        let unsent: Vec<(String, ManifestEntry)> = reader_intended
            .iter()
            .filter(|(path, entry)| entry.b.is_empty() && merged_texts.contains_key(*path))
            .map(|(path, entry)| (path.clone(), entry.clone()))
            .collect();
        for (path, merged) in unsent {
            let Some(text) = merged_texts.get(&path) else {
                continue;
            };
            let mut entry = match self.upload_file(&path, text.as_bytes(), &mut journal).await {
                Err(error) if is_stale_epoch(&error) => {
                    return Ok(self.cut_short(report, &state));
                }
                Err(error) => return self.held_back(error, report, &state),
                Ok(entry) => entry,
            };
            entry.n = merged.n;
            reader_intended.insert(path, entry);
        }
        journal.sealed_keep = held.iter().map(|path| names::fold(path)).collect();
        // Every note of the list has an id of its own.
        one_id_each(&mut reader_intended, &pull_snapshot);
        for (path, entry) in &mut reader_intended {
            if entry.n.is_empty() && !is_own_file(path) {
                entry.n.insert(self.mint_note_id()?);
            }
            if let Some(mine) = pushed_snapshot.get_mut(path)
                && mine.h == entry.h
            {
                mine.clone_from(entry);
            }
        }
        let mut delta_upserts: BTreeMap<String, ManifestEntry> = BTreeMap::new();
        for (path, entry) in &reader_intended {
            // A change of the ids alone is sent too.
            let same = reader_base.get(path) == Some(entry);
            if !same {
                delta_upserts.insert(path.clone(), entry.clone());
            }
        }
        let delta_deletes: Vec<String> = reader_base
            .keys()
            .filter(|p| !reader_intended.contains_key(*p))
            .cloned()
            .collect();
        // Names (§7.2): a version leaves the list's names once a device
        // that held it has sent what it merged it into.
        let mut left_out = remote.left_out.clone();
        for (path, entry) in &changed {
            if let Some(named) = left_out.get_mut(path) {
                named.remove(&entry.h);
                if let Some(hash) = dropped.get(path) {
                    named.remove(hash);
                }
            }
        }
        // A file left alone is published as the merge has it, so its names are the merge's.
        for &path in &held {
            left_out.remove(path);
            if let Some(named) = merged_left_out.get(path) {
                left_out.insert(path.to_string(), named.clone());
            }
        }
        left_out.retain(|_, named| !named.is_empty());
        let names = changed_names(&folded.left_out, &left_out);
        // Empty-merge rule (RC5/RM3): an empty merge is published only
        // when the folded heads' snapshots are not all content-equal.
        let heads_snapshots_equal = {
            let mut heads_iter = folded.heads.iter();
            match heads_iter.next() {
                None => true,
                Some(first_id) => {
                    let first = snapshot_at(&graph, first_id)?;
                    heads_iter.all(|head| {
                        snapshot_at(&graph, head)
                            .is_ok_and(|snap| crate::graph::entries_content_equal(&first, &snap))
                    })
                }
            }
        };
        let merge_needed = folded.heads.len() > 1 && !heads_snapshots_equal;
        // A device joined or was removed: only a snapshot carries the list.
        let roster = self.list_to_publish(&remote.roster).await?;
        let list_differs = !same_devices(&roster, &remote.roster);
        let renamed = renamed(
            &self.session.identity,
            &remote.roster,
            &self.config.device_name,
        );
        if !delta_upserts.is_empty()
            || !delta_deletes.is_empty()
            || !names.is_empty()
            || merge_needed
            || list_differs
            || renamed
        {
            let published = self
                .publish_manifest(
                    &mut journal,
                    &graph,
                    &folded,
                    (&remote.roster, roster),
                    &reader_intended,
                    &delta_upserts,
                    &delta_deletes,
                    (names, left_out),
                    prune_stalled || list_differs || renamed,
                )
                .await;
            let (published, hash, roster, since) = match published {
                Err(error) if is_stale_epoch(&error) => {
                    return Ok(self.cut_short(report, &state));
                }
                Err(error) => return self.held_back(error, report, &state),
                Ok(published) => published,
            };
            report.published = Some(published);
            // What was sent is told too, as the scan that chose it saw it: a watcher may
            // report the edit only now. A file changed after that look is still one.
            let held_here =
                |path: &str| skipped.contains(path) || push_skips.iter().any(|skip| skip == path);
            for path in changed.keys().chain(&deleted).filter(|p| !held_here(p)) {
                self.written.push(Written {
                    path: path.clone(),
                    left: post_index.get(path).map(|file| Meta {
                        len: file.size,
                        modified_ms: file.modified_ms,
                    }),
                });
            }
            // Push commit (RC2): only now, after the manifest PUT
            // succeeded, do base texts advance to the published
            // entries' bytes (re-read and hash-verified on store).
            for (path, entry) in &changed {
                if let Some(old) = pull_snapshot.get(path)
                    && old.h != entry.h
                {
                    let old_hash = old.h.clone();
                    self.delete_base_text_unref(&old_hash, &pushed_snapshot, None)
                        .await?;
                }
                // Notes-only base copies (RC6); a file that vanished
                // since the upload simply keeps its lazy refetch (FM10).
                if crate::strategy::classify(path) == crate::strategy::MergeStrategy::Markdown3Way
                    && let Ok(bytes) = self.local_bytes(path).await
                {
                    self.store_base_text(&entry.h, &bytes).await?;
                }
            }
            for path in &deleted {
                if let Some(old) = pull_snapshot.get(path) {
                    let old_hash = old.h.clone();
                    self.delete_base_text_unref(&old_hash, &pushed_snapshot, None)
                        .await?;
                }
            }
            state.snapshot = pushed_snapshot;
            state.head = Some(published.to_string());
            state.synced = vec![(published.to_string(), hex_encode(&hash))];
            if report.skipped_dirty.is_empty() {
                state.applied.clone_from(&state.head);
            }
            state.roster = roster;
            state.since_snapshot = since;
        } else {
            state.snapshot = sent;
            state.roster = remote.roster.clone();
            state.since_snapshot = folded.since_snapshot;
        }
        // What this round published for the first time is tied too.
        tie(&mut state.known, &state.snapshot, &hosted, &post_local);
        report.more = deferred;
        state.local_index = post_index;
        self.take_notes(&mut state, &mut report, again);
        self.save_state_and_compact(&state, &mut journal).await?;
        report.head = state.head.as_ref().and_then(|h| h.parse().ok());
        if self.session.head_manifest_id.is_none()
            && let Some(head) = report.head
        {
            let mut client = Client::try_new(
                self.http,
                self.secrets,
                self.clock,
                self.config.clone(),
                self.rng,
            )?;
            client.keep_anchor(&mut self.session, head).await?;
        }
        self.blob_cache.clear();
        Ok(report)
    }
}

impl<V: Vault + Sync, R: RandomSource + Send, H: HistoryHook> SyncEngine<'_, V, R, H> {
    /// Publishes the round's manifest (delta against every folded head, or
    /// a snapshot past the §7.4 triggers). Sealed bytes are stored and
    /// journaled before the PUT, so a crash resumes by resend (round start).
    /// Returns (blob id, hash, roster, `since_snapshot` after publish).
    #[allow(clippy::too_many_arguments)]
    async fn publish_manifest(
        &mut self,
        journal: &mut UploadJournal,
        graph: &BTreeMap<String, GraphManifest>,
        folded: &FoldedGraph,
        (remote_roster, listed): (&[RosterEntry], Vec<RosterEntry>),
        new_snapshot: &BTreeMap<String, ManifestEntry>,
        changed: &BTreeMap<String, ManifestEntry>,
        deleted: &[String],
        (names, left_out): (LeftOut, LeftOut),
        force_snapshot: bool,
    ) -> Result<(BlobId, [u8; 32], Vec<RosterEntry>, usize), EngineError> {
        // Stall mitigation (design A): a merged fork whose prune
        // stalled publishes its merge as a snapshot, which dominates
        // every stored node and lets the next prune resume.
        let snapshot_needed = folded.since_snapshot >= SNAPSHOT_AFTER_DELTAS || force_snapshot;
        let fingerprint = device_fingerprint_text(&self.session.identity.ed_pub());
        let mut parents = folded.heads.clone();
        let mut parent_hashes: BTreeMap<String, String> = folded
            .heads
            .iter()
            .filter_map(|id| Some((id.clone(), hex_encode(&graph.get(id)?.hash))))
            .collect();
        // What this round says goes out as a delta, always: a summary only
        // restates its parent, and what a device wrote itself is looked for in
        // its deltas (§7.2 "Your own words").
        let says_something =
            !changed.is_empty() || !deleted.is_empty() || !names.is_empty() || parents.len() > 1;
        let mut published = None;
        if says_something || !snapshot_needed {
            let delta = DeltaManifest {
                v: crate::manifest::MANIFEST_VERSION,
                parents: parents.clone(),
                parent_hashes: parent_hashes.clone(),
                key_epoch: self.session.epoch,
                at: self.clock.now_ms(),
                device: fingerprint.clone(),
                device_name: self.config.device_name.clone(),
                upserts: changed.clone(),
                deletes: deleted.to_vec(),
                left_out: names,
                extra: folded.extra.clone(),
            };
            let (blob_id, hash) = self
                .put_manifest(journal, Kind::Manifest, &delta.encode())
                .await?;
            parent_hashes = BTreeMap::from([(blob_id.to_string(), hex_encode(&hash))]);
            parents = vec![blob_id.to_string()];
            published = Some((
                blob_id,
                hash,
                remote_roster.to_vec(),
                folded.since_snapshot + 1,
            ));
        }
        if snapshot_needed {
            // Roster changes ride engine snapshots (RC8). Only the engine
            // writes snapshots after creation.
            let snapshot = SnapshotManifest {
                v: crate::manifest::MANIFEST_VERSION,
                key_epoch: self.session.epoch,
                at: self.clock.now_ms(),
                device: fingerprint,
                device_name: self.config.device_name.clone(),
                parents,
                parent_hashes,
                files: new_snapshot.clone(),
                roster: listed.clone(),
                left_out,
                extra: folded.extra.clone(),
            };
            let encoded = snapshot.encode();
            if encoded.len() > MAX_SNAPSHOT_BYTES {
                return Err(EngineError::BadState);
            }
            let (blob_id, hash) = self
                .put_manifest(journal, Kind::SnapshotManifest, &encoded)
                .await?;
            published = Some((blob_id, hash, listed, 0));
        }
        published.ok_or(EngineError::BadState)
    }

    /// Seals, signs and sends one manifest. Returns its id and the hash a
    /// later one names it by.
    async fn put_manifest(
        &mut self,
        journal: &mut UploadJournal,
        kind: Kind,
        encoded: &[u8],
    ) -> Result<(BlobId, [u8; 32]), EngineError> {
        let blob_id = BlobId::generate(self.rng)?;
        let sealed = delu_crypt::seal(
            self.rng,
            self.session.vault_key.as_bytes(),
            kind,
            self.session.epoch,
            self.session.vault_id,
            blob_id,
            encoded,
        )?;
        let (sealed, hash) = sign_change(
            &self.session.identity.signing,
            self.session.vault_id,
            blob_id,
            sealed,
        )?;
        let key = sealed_key(self.session.vault_id, &blob_id.to_string());
        self.state_store.put(&key, &sealed).await?;
        self.append_journal(
            journal,
            JournalRecord::Sealed {
                blob: blob_id.to_string(),
                keep: journal.sealed_keep.clone(),
            },
        )
        .await?;
        self.signed_put(blob_id, &sealed).await?;
        // Published: mirror clears pending state; the final state save
        // compacts the records away. A crash before that save resends
        // the sealed bytes (ExistsSame) and replays the uploads.
        journal.sealed_manifest = None;
        journal.uploads.clear();
        Ok((blob_id, hash))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The heads a round folded come back with the journal, ahead of the state
    /// that is saved at its end.
    #[test]
    fn the_journal_gives_back_what_was_folded_before_the_files_it_applied() {
        let mut state = SyncState::default();
        let synced = vec![("head".to_string(), "00".to_string())];
        let journal = UploadJournal {
            synced: Some(synced.clone()),
            ..UploadJournal::default()
        };
        replay_commits(&journal, &mut state);
        assert_eq!(state.synced, synced);
        replay_commits(&UploadJournal::default(), &mut state);
        assert_eq!(
            state.synced, synced,
            "a journal without one changes nothing"
        );
    }
}

#[cfg(test)]
mod ids {
    use super::*;

    #[test]
    fn an_id_is_in_one_entry() {
        let id = NoteId::from_bytes([1; 8]);
        let entry = |ids: &[NoteId]| ManifestEntry {
            n: ids.iter().copied().collect(),
            ..ManifestEntry::from_chunks(&[], b"")
        };
        let both = |a: &str, b: &str| {
            BTreeMap::from([(a.to_owned(), entry(&[id])), (b.to_owned(), entry(&[id]))])
        };
        let mut list = both("a.md", "b.md");
        one_id_each(
            &mut list,
            &BTreeMap::from([("b.md".to_owned(), entry(&[id]))]),
        );
        assert!(list["a.md"].n.is_empty() && list["b.md"].n.contains(&id));
        let mut list = both("a.md", "b.md");
        one_id_each(&mut list, &BTreeMap::new());
        assert!(list["a.md"].n.contains(&id) && list["b.md"].n.is_empty());
    }
}
