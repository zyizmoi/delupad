//! Per-document version history. A snapshot is the previous on-disk text of
//! a document, kept verbatim under `.delu/library/history/<id>/`. The directory is its own
//! index: no global manifest to merge, back up or corrupt. Older builds do
//! not read this directory, so the layout needs no FORMAT bump.

use crate::vfs::PathExt as _;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const MIN_LIMIT: u32 = 1;
pub const MAX_LIMIT: u32 = 30;
pub const DEFAULT_LIMIT: u32 = 20;
/// Two automatic snapshots of one document are at least this far apart (s).
pub const MIN_INTERVAL: u64 = 300;
/// Ceiling for every file under `history/` in one library.
pub const LIBRARY_BUDGET: u64 = 200 << 20;
/// How long a pinned snapshot stays protected from pruning (ms): 30 days.
/// The newest pre-sync-pinned snapshot of a document is protected
/// beyond that too (see [`PinReason::PreSync`]).
pub const PIN_KEEP_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// Sub-ceiling for pinned snapshots, inside [`LIBRARY_BUDGET`] (H2):
/// pinned bytes count toward the library budget, and past this many
/// bytes the oldest pins go first (never a named snapshot, never the
/// newest pre-sync pin of a document, never a document's only
/// snapshot). Settings shows the pinned total beside this cap
/// (`pinned_bytes`).
pub const PINNED_BUDGET: u64 = 50 << 20;
/// Throttle for pre-sync pins of one document (ms): the newest
/// pre-sync pin is always kept pinned, but an older one within this
/// gap of the next newer kept pin is demoted — its pin file is
/// removed and the copy lives on as an ordinary snapshot (R2-H1) —
/// so a sync round-tripping every few seconds cannot mint a pinned
/// copy per round (H2). The newest copy — the one a delete would
/// lose — is never demoted.
pub const PIN_MIN_GAP_MS: u64 = 60 * 60 * 1000;

/// Why a snapshot is pinned against pruning. The pin is a small file
/// beside the snapshot (`<snapshot>.pin`) holding the reason; both
/// pruning passes (`trim`, the library budget) honour it. Pinned
/// bytes count toward [`LIBRARY_BUDGET`] under their own sub-cap
/// ([`PINNED_BUDGET`]) since H2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinReason {
    /// A sync round saved this on-device version before changing,
    /// deleting or renaming the file. Protected for [`PIN_KEEP_MS`],
    /// and the newest such snapshot per document is kept beyond that.
    /// [`unpin_for_doc`] never releases these early.
    PreSync,
    /// An outside overwrite would have destroyed this text (the
    /// data-safety M4 case). Same 30-day protection, but opening the
    /// document's History releases the pin ([`unpin_for_doc`]): the
    /// person has seen the rescued text by then.
    Overwritten,
}

impl PinReason {
    fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::PreSync => b"presync",
            Self::Overwritten => b"overwritten",
        }
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"presync" => Some(Self::PreSync),
            b"overwritten" => Some(Self::Overwritten),
            _ => None,
        }
    }
}

/// What a [`snapshot_presync`] / [`snapshot_pinned`] call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOutcome {
    /// A new snapshot file was written.
    Written,
    /// The newest snapshot already held these bytes; it was pinned
    /// instead of copying again (content deduplication).
    AlreadyNewest,
    /// Empty bytes: there is no on-device version to lose, nothing written.
    Empty,
}

/// The pin file that protects a snapshot from pruning:
/// `<snapshot>.pin`, beside the snapshot like its label, holding the
/// [`PinReason`] as text.
fn pin_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.pin"))
}

fn is_pin(name: &str) -> bool {
    name.ends_with(".pin") && safe_name(name.trim_end_matches(".pin"))
}

/// The reason `name` is pinned in `dir`, when it is.
fn pin_reason(dir: &Path, name: &str) -> Option<PinReason> {
    let bytes = crate::vfs::read(pin_path(dir, name)).ok()?;
    PinReason::from_bytes(bytes.trim_ascii())
}

/// Release every [`PinReason::Overwritten`] pin of one document, in
/// History and in the trash alike. Call this when the person opens the
/// document's History: they have seen the rescued text, so the pin has
/// done its work and the snapshot is ordinary from here on.
/// [`PinReason::PreSync`] pins keep their full window regardless.
/// Best-effort: a pin that cannot be read or removed stays.
pub fn unpin_for_doc(internal_dir: &Path, id: &str) {
    for trashed in [false, true] {
        let dir = base(internal_dir, trashed).join(id);
        for v in list_with(internal_dir, id, trashed, false) {
            if pin_reason(&dir, &v.name) == Some(PinReason::Overwritten) {
                let _ = crate::vfs::remove_file(pin_path(&dir, &v.name));
            }
        }
    }
}

/// A snapshot file extension: short lowercase alphanumerics, never the
/// sidecar suffixes (`name`, `pin`) a snapshot's own files carry, and
/// never `tmp` (an interrupted atomic write's leftover, M2). The one
/// definition, shared with the app's sync extension mapping (N1).
pub fn valid_ext(ext: &str) -> bool {
    !ext.is_empty()
        && ext.len() <= 8
        && ext != "name"
        && ext != "pin"
        && ext != "tmp"
        && ext
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

pub fn default_history_limit() -> u32 {
    DEFAULT_LIMIT
}
pub fn clamp_limit(n: u32) -> u32 {
    n.clamp(MIN_LIMIT, MAX_LIMIT)
}

/// Keep the 20 snapshots by default; a library restored from an old build has
/// no `history_limit` and must not silently keep zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub ms: u64,
    pub size: u64,
    /// 命名版本: a name the user gave this snapshot (A3). Stored beside the
    /// snapshot in `<name>.name` so the JSON-free directory stays the index.
    pub label: Option<String>,
}

/// Longest label kept; longer input is cut rather than refused.
pub const MAX_LABEL: usize = 40;

// `internal_dir` is the library's `.delu/library/`; the 回收站's snapshots sit beside, not
// inside, `trash/`, whose entries are trashed documents.
fn history_dir(internal_dir: &Path) -> PathBuf {
    internal_dir.join("history")
}
fn trash_dir(internal_dir: &Path) -> PathBuf {
    internal_dir.join("history-trash")
}
fn base(internal_dir: &Path, trashed: bool) -> PathBuf {
    if trashed {
        trash_dir(internal_dir)
    } else {
        history_dir(internal_dir)
    }
}

/// A snapshot's label file: `<snapshot>.name`, next to the snapshot.
fn label_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.name"))
}

fn label_of(dir: &Path, name: &str) -> Option<String> {
    let text = crate::vfs::read_to_string(label_path(dir, name)).ok()?;
    let label = text.lines().next().unwrap_or("").trim().to_string();
    (!label.is_empty()).then_some(label)
}

/// Set or clear a snapshot's name. An empty name removes the file rather than
/// leaving a blank one behind.
pub fn set_label(
    internal_dir: &Path,
    id: &str,
    name: &str,
    label: Option<&str>,
    trashed: bool,
) -> Result<()> {
    anyhow::ensure!(safe_name(name), "Not a version file name");
    let dir = base(internal_dir, trashed).join(id);
    let path = label_path(&dir, name);
    let text: String = label
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(MAX_LABEL)
        .collect();
    if text.is_empty() {
        match crate::vfs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    } else {
        crate::vfs::create_dir_all(&dir)?;
        crate::store::write_atomic(&path, text.as_bytes())
    }
}

/// The file recording which library path a derived-id (`p-<hash>`)
/// snapshot folder belongs to: `path.txt`, beside the snapshots.
/// It is not a snapshot (`safe_name` refuses it), and it moves and
/// dies with the folder like a label or a pin.
const ORIGIN_NAME: &str = "path.txt";

fn is_origin(name: &str) -> bool {
    name == ORIGIN_NAME
}

/// A library-relative path a snapshot folder may restore to: non-empty,
/// relative, and with no empty or `..` segment, so a recorded (or
/// tampered-with) origin can never escape the library root.
fn safe_origin_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|seg| !seg.is_empty() && seg != ".." && seg != ".")
}

/// Record the library path `path` for the snapshots kept under `id`
/// (the derived `p-<hash>` ids of sidecars, attachments and notes no
/// store id names, H1): without it the folder is unreachable — nothing
/// says which file its snapshots belong to.
pub fn set_origin_path(internal_dir: &Path, id: &str, path: &str) -> Result<()> {
    anyhow::ensure!(safe_origin_path(path), "Not a library-relative path");
    let dir = history_dir(internal_dir).join(id);
    crate::vfs::create_dir_all(&dir)?;
    crate::store::write_atomic(&dir.join(ORIGIN_NAME), path.as_bytes())
}

/// The library path recorded for `id`'s snapshots, when one is.
pub fn origin_path(internal_dir: &Path, id: &str, trashed: bool) -> Option<String> {
    let text =
        crate::vfs::read_to_string(base(internal_dir, trashed).join(id).join(ORIGIN_NAME)).ok()?;
    let path = text.lines().next().unwrap_or("").trim().to_string();
    safe_origin_path(&path).then_some(path)
}

/// One derived-id snapshot folder and the path it belongs to (H1):
/// reachable History for a file no document id names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSnapshot {
    pub id: String,
    pub path: String,
    pub trashed: bool,
    pub versions: Vec<Version>,
}

/// Every snapshot folder with a recorded origin path, newest versions
/// first within each. Folders without snapshots are left out.
pub fn path_snapshots(internal_dir: &Path) -> Vec<PathSnapshot> {
    let mut out = vec![];
    for trashed in [false, true] {
        let root = base(internal_dir, trashed);
        let Ok(dirs) = crate::vfs::read_dir(&root) else {
            continue;
        };
        for d in dirs.flatten() {
            let Some(id) = d.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Some(path) = origin_path(internal_dir, &id, trashed) else {
                continue;
            };
            let versions = list_with(internal_dir, &id, trashed, false);
            if !versions.is_empty() {
                out.push(PathSnapshot {
                    id,
                    path,
                    trashed,
                    versions,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Restore one snapshot of a derived-id folder to the path it belongs
/// to under `root` (its recorded origin; the newest snapshot, or
/// `name` when given), creating parent folders. Restore is through
/// History and the Trash only (owner decision) — this is the History
/// side for files no document History can show. The origin is
/// re-validated, so it can never write outside `root`.
pub fn restore_origin_snapshot(
    internal_dir: &Path,
    id: &str,
    trashed: bool,
    name: Option<&str>,
    root: &Path,
) -> Result<PathBuf> {
    let origin =
        origin_path(internal_dir, id, trashed).context("This snapshot folder has no path")?;
    let versions = list_with(internal_dir, id, trashed, false);
    let version = match name {
        Some(name) => versions
            .iter()
            .find(|v| v.name == name)
            .context("No such version")?,
        None => versions.first().context("No versions to restore")?,
    };
    let bytes = read_bytes(internal_dir, id, &version.name, trashed)?;
    let dest = root.join(&origin);
    if let Some(parent) = dest.parent() {
        crate::vfs::create_dir_all(parent)?;
    }
    crate::store::write_atomic(&dest, &bytes)?;
    Ok(dest)
}

/// `<13-digit ms>-<8 hex>.<ext>`; the fixed-width stamp sorts by time. The extension is any short lowercase one (`md`, `xml`, `jsonl`, …) but never a sidecar suffix, so label and marker files are not snapshots.
pub fn stamp(name: &str) -> Option<u64> {
    name.split_once('-')?.0.parse().ok()
}

fn safe_name(name: &str) -> bool {
    !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && stamp(name).is_some()
        // Exactly one dot (M2): `split_once`, so the extension of
        // `1700000000000-abcd1234.md.<uuid>.tmp` — a leftover temp file
        // of an interrupted atomic write — is `md.<uuid>.tmp`, which
        // `valid_ext` refuses, instead of the innocent last `tmp`.
        && name.split_once('.').is_some_and(|(_, ext)| valid_ext(ext))
}

/// Where a snapshot is.
pub fn path(internal_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<PathBuf> {
    anyhow::ensure!(safe_name(name), "Not a version file name");
    Ok(base(internal_dir, trashed).join(id).join(name))
}

pub fn read_bytes(internal_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<Vec<u8>> {
    crate::vfs::read(path(internal_dir, id, name, trashed)?)
        .with_context(|| format!("Could not read version {name}"))
}

/// A label file moves and dies with its snapshot.
fn is_label(name: &str) -> bool {
    name.ends_with(".name") && safe_name(name.trim_end_matches(".name"))
}

/// Newest first. A missing directory is simply an empty history.
pub fn list(internal_dir: &Path, id: &str, trashed: bool) -> Vec<Version> {
    list_with(internal_dir, id, trashed, true)
}

/// `list`, reading each snapshot's label only when `labels` (the history UI);
/// a save needs only names, times and sizes.
fn list_with(internal_dir: &Path, id: &str, trashed: bool, labels: bool) -> Vec<Version> {
    let mut out = vec![];
    let dir = base(internal_dir, trashed).join(id);
    let Ok(entries) = crate::vfs::read_dir(&dir) else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(ms) = stamp(&name) else { continue };
        if !safe_name(&name) {
            continue;
        }
        let size = e.metadata().map_or(0, |m| m.len());
        let label = if labels { label_of(&dir, &name) } else { None };
        out.push(Version {
            name,
            ms,
            size,
            label,
        });
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

pub fn read(internal_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<String> {
    anyhow::ensure!(safe_name(name), "Not a version file name");
    crate::vfs::read_to_string(base(internal_dir, trashed).join(id).join(name))
        .with_context(|| format!("Could not read version {name}"))
}

pub fn remove(internal_dir: &Path, id: &str, name: &str, trashed: bool) -> Result<()> {
    anyhow::ensure!(safe_name(name), "Not a version file name");
    let dir = base(internal_dir, trashed).join(id);
    let p = dir.join(name);
    let _ = crate::vfs::remove_file(label_path(&dir, name));
    let _ = crate::vfs::remove_file(pin_path(&dir, name));
    match crate::vfs::remove_file(&p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Save `previous` as one version. The caller treats every error as a
/// warning: a history failure must never fail the document's own save.
pub fn snapshot(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &str,
    ms: u64,
    limit: u32,
    force: bool,
) -> Result<()> {
    if !valid_ext(ext) {
        return Ok(());
    }
    snapshot_bytes(internal_dir, id, ext, previous.as_bytes(), ms, limit, force)
}

/// `snapshot` for any kept kind (`xml`, `md`), as bytes.
pub fn snapshot_bytes(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &[u8],
    ms: u64,
    limit: u32,
    force: bool,
) -> Result<()> {
    // The library's budget can only be passed when a snapshot was written.
    if write_snapshot(internal_dir, id, ext, previous, ms, limit, force)? {
        trim_library(internal_dir, ms);
    }
    Ok(())
}

/// `snapshot_bytes` leaving the library's budget to the caller (`fit_budget` once
/// after many, as a move that rewrites the links in hundreds of pages does).
pub fn snapshot_unbudgeted(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &[u8],
    ms: u64,
    limit: u32,
    force: bool,
) -> Result<()> {
    write_snapshot(internal_dir, id, ext, previous, ms, limit, force).map(|_| ())
}

/// Save `previous` as a pinned snapshot for `reason`, throttled in
/// `trim` (see [`PIN_MIN_GAP_MS`]). Content-deduplicated: when the
/// holds these bytes it is pinned instead of copied (a
/// [`PinReason::PreSync`] pin is never downgraded). The library budget
/// is left to the caller (`fit_budget` once per round), like
/// [`snapshot_unbudgeted`].
///
/// # Errors
/// An invalid `ext`, or any filesystem failure writing the snapshot or
/// its pin. Callers on a sync path must treat an error as refusal.
pub fn snapshot_pinned(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &[u8],
    ms: u64,
    limit: u32,
    reason: PinReason,
) -> Result<SnapshotOutcome> {
    anyhow::ensure!(valid_ext(ext), "Not a snapshot extension");
    if previous.is_empty() {
        return Ok(SnapshotOutcome::Empty);
    }
    let mut versions = list_with(internal_dir, id, false, false);
    let dir = history_dir(internal_dir).join(id);
    if let Some(last) = versions.first()
        && read_bytes(internal_dir, id, &last.name, false).is_ok_and(|s| s == previous)
    {
        crate::vfs::create_dir_all(&dir)?;
        if pin_reason(&dir, &last.name) != Some(PinReason::PreSync) {
            crate::store::write_atomic(&pin_path(&dir, &last.name), reason.as_bytes())?;
        }
        return Ok(SnapshotOutcome::AlreadyNewest);
    }
    let ms = versions
        .first()
        .map_or(ms, |last| ms.max(last.ms.saturating_add(1)));
    crate::vfs::create_dir_all(&dir)?;
    let name = format!("{ms:013}-{}.{ext}", &uuid::Uuid::new_v4().to_string()[..8]);
    crate::store::write_atomic(&dir.join(&name), previous)?;
    crate::store::write_atomic(&pin_path(&dir, &name), reason.as_bytes())?;
    versions.insert(
        0,
        Version {
            name,
            ms,
            size: previous.len() as u64,
            label: None,
        },
    );
    trim(internal_dir, id, &mut versions, limit, ms);
    Ok(SnapshotOutcome::Written)
}

/// Save `previous` as a pre-sync snapshot: the on-device version of a
/// file a sync round is about to change, delete or rename. The snapshot
/// is pinned [`PinReason::PreSync`], so pruning protects it (see
/// [`snapshot_pinned`]); a failed snapshot must refuse the change.
pub fn snapshot_presync(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &[u8],
    ms: u64,
    limit: u32,
) -> Result<SnapshotOutcome> {
    snapshot_pinned(
        internal_dir,
        id,
        ext,
        previous,
        ms,
        limit,
        PinReason::PreSync,
    )
}

/// `snapshot_unbudgeted`, saying whether a snapshot was written.
fn write_snapshot(
    internal_dir: &Path,
    id: &str,
    ext: &str,
    previous: &[u8],
    mut ms: u64,
    limit: u32,
    force: bool,
) -> Result<bool> {
    if previous.is_empty() || !valid_ext(ext) {
        return Ok(false);
    }
    let mut versions = list_with(internal_dir, id, false, false);
    if let Some(last) = versions.first() {
        // The same text never adds a snapshot, forced or not: 保存当前版本
        // twice in a row leaves one row.
        if read_bytes(internal_dir, id, &last.name, false).is_ok_and(|s| s == previous) {
            return Ok(false);
        }
        // Autosave fires on a 500ms debounce; the interval keeps a long
        // editing session from filling the list.
        if !force && ms.saturating_sub(last.ms) < MIN_INTERVAL * 1000 {
            return Ok(false);
        }
        // Two saves within a millisecond (a forced one right after an autosave) still list in order:
        // the names sort by time, and the random suffix would otherwise decide.
        ms = ms.max(last.ms.saturating_add(1));
    }
    let dir = history_dir(internal_dir).join(id);
    crate::vfs::create_dir_all(&dir)?;
    let name = format!("{ms:013}-{}.{ext}", &uuid::Uuid::new_v4().to_string()[..8]);
    crate::store::write_atomic(&dir.join(&name), previous)?;
    versions.insert(
        0,
        Version {
            name,
            ms,
            size: previous.len() as u64,
            label: None,
        },
    );
    trim(internal_dir, id, &mut versions, limit, ms);
    Ok(true)
}

/// The library's history back under `LIBRARY_BUDGET` and the pinned
/// sub-cap, at `now_ms` (an input: core logic never reads a clock,
/// M1), after `snapshot_unbudgeted`.
pub fn fit_budget(internal_dir: &Path, now_ms: u64) {
    trim_library(internal_dir, now_ms)
}

/// Total bytes of pinned snapshots in the library, against their
/// sub-cap [`PINNED_BUDGET`] inside [`LIBRARY_BUDGET`] (see
/// [`trim_library`]'s rule via `fit_budget`). Settings shows this
/// beside the cap in the Version history row, so the cost of sync
/// backups stays visible (H2).
pub fn pinned_bytes(internal_dir: &Path) -> u64 {
    let mut total = 0u64;
    for root in [history_dir(internal_dir), trash_dir(internal_dir)] {
        let Ok(dirs) = crate::vfs::read_dir(&root) else {
            continue;
        };
        for d in dirs.flatten() {
            let Ok(files) = crate::vfs::read_dir(d.path()) else {
                continue;
            };
            let files: Vec<_> = files.flatten().collect();
            for f in &files {
                let name = f.file_name().to_string_lossy().into_owned();
                if safe_name(&name)
                    && files
                        .iter()
                        .any(|g| g.file_name().to_string_lossy() == format!("{name}.pin"))
                {
                    total += f.metadata().map_or(0, |m| m.len());
                }
            }
        }
    }
    total
}

/// The document's limit on unnamed snapshots (newest first in `versions`). A
/// snapshot the user named stays out of that count: it goes only once more
/// than `MAX_LIMIT` named ones are kept, the oldest first. A pinned
/// snapshot (pin file present) also stays out of the count while
/// protected: any pin younger than [`PIN_KEEP_MS`] at `now_ms` (the
/// stamp of the snapshot just taken), and the newest
/// [`PinReason::PreSync`] pin beyond that. Older pre-sync pins within
/// [`PIN_MIN_GAP_MS`] of the next newer kept one are demoted (H2
/// throttle, R2-H1): only the pin file goes, so the copy becomes an
/// ordinary snapshot under the plain/named limit, exactly as main
/// kept these pre-images. An expired pin drops like an ordinary
/// snapshot, pin file and all.
fn trim(internal_dir: &Path, id: &str, versions: &mut Vec<Version>, limit: u32, now_ms: u64) {
    let keep = clamp_limit(limit) as usize;
    let dir = history_dir(internal_dir).join(id);
    let (mut plain, mut named) = (0usize, 0usize);
    let mut presync_kept_ms: Option<u64> = None;
    versions.retain(|v| {
        let young = now_ms.saturating_sub(v.ms) < PIN_KEEP_MS;
        let kept = match pin_reason(&dir, &v.name) {
            Some(PinReason::PreSync) => {
                // Throttle (H2): the newest pre-sync pin always stays
                // pinned. An older pin at least PIN_MIN_GAP_MS older
                // than the next newer kept pin stays pinned too while
                // young. Within the gap it is demoted (R2-H1): remove
                // only the pin file and let the copy live on as an
                // ordinary snapshot under the plain/named limit, as
                // main kept these pre-images — never delete the copy
                // for throttling alone. An expired pin still drops.
                let pinned = match presync_kept_ms {
                    None => true,
                    Some(newer) => young && newer.saturating_sub(v.ms) >= PIN_MIN_GAP_MS,
                };
                if pinned {
                    presync_kept_ms = Some(v.ms);
                    true
                } else if young {
                    let _ = crate::vfs::remove_file(pin_path(&dir, &v.name));
                    if label_path(&dir, &v.name).fs_is_file() {
                        named += 1;
                        named <= MAX_LIMIT as usize
                    } else {
                        plain += 1;
                        plain <= keep
                    }
                } else {
                    false
                }
            }
            Some(PinReason::Overwritten) => young,
            None if label_path(&dir, &v.name).fs_is_file() => {
                named += 1;
                named <= MAX_LIMIT as usize
            }
            None => {
                plain += 1;
                plain <= keep
            }
        };
        if !kept {
            let _ = crate::vfs::remove_file(label_path(&dir, &v.name));
            let _ = crate::vfs::remove_file(pin_path(&dir, &v.name));
            let _ = crate::vfs::remove_file(dir.join(&v.name));
        }
        kept
    });
    if versions.is_empty() {
        let _ = crate::vfs::remove_dir(&dir);
    }
}

/// Global ceiling: drop the oldest snapshots across all documents, the
/// 回收站's included (theirs first), until the library fits again. Named
/// snapshots count but are never dropped here, and neither are protected
/// pinned ones: every pin younger than [`PIN_KEEP_MS`] at `now_ms`
/// (passed in, M1; a future stamp counts as young), and the newest
/// [`PinReason::PreSync`] pin per document beyond that. Pinned bytes count toward the budget (H2)
/// under their own sub-cap [`PINNED_BUDGET`]: past it, the oldest pins
/// go first (a second pass below), but never a named snapshot, never
/// the newest pre-sync pin of a document, and never a document's only
/// snapshot — a sync-deleted or sync-overwritten file's only rescued
/// copy must survive. Per-document limits are applied first, so a
/// single long note cannot starve the rest. If only protected
/// snapshots remain over a ceiling, the library stays over it until a
/// later pass can drop some. [`pinned_bytes`] reports the pinned
/// total (Settings shows it beside the cap).
fn trim_library(internal_dir: &Path, now_ms: u64) {
    // (in the trash, ms, size, path, named, pin reason, parent dir)
    let mut all: Vec<(bool, u64, u64, PathBuf, bool, Option<PinReason>, PathBuf)> = vec![];
    for (trashed, root) in [
        (false, history_dir(internal_dir)),
        (true, trash_dir(internal_dir)),
    ] {
        let Ok(dirs) = crate::vfs::read_dir(root) else {
            continue;
        };
        for d in dirs.flatten() {
            let Ok(files) = crate::vfs::read_dir(d.path()) else {
                continue;
            };
            let files: Vec<_> = files.flatten().collect();
            let sibling = |name: &str, suffix: &str| {
                let wanted = format!("{name}{suffix}");
                files
                    .iter()
                    .any(|f| f.file_name().to_string_lossy() == wanted)
            };
            for f in &files {
                let name = f.file_name().to_string_lossy().into_owned();
                let Some(ms) = stamp(&name) else { continue };
                if !safe_name(&name) {
                    continue;
                }
                let size = f.metadata().map_or(0, |m| m.len());
                let parent = f
                    .path()
                    .parent()
                    .map_or_else(PathBuf::new, Path::to_path_buf);
                let pin = if sibling(&name, ".pin") {
                    crate::vfs::read(d.path().join(format!("{name}.pin")))
                        .ok()
                        .and_then(|b| PinReason::from_bytes(b.trim_ascii()))
                } else {
                    None
                };
                all.push((
                    trashed,
                    ms,
                    size,
                    f.path(),
                    sibling(&name, ".name"),
                    pin,
                    parent,
                ));
            }
        }
    }
    // (M1: `now_ms` is an input, never the newest stamp in the library.
    // A future-stamped snapshot — a device clock once wrong, another
    // device ahead in time — saturates to age 0 below and counts as
    // young, so it cannot expire every real pin around it.)
    let mut newest_presync: std::collections::BTreeMap<PathBuf, u64> =
        std::collections::BTreeMap::new();
    for (_, ms, _, _, _, pin, parent) in &all {
        if *pin == Some(PinReason::PreSync) {
            let slot = newest_presync.entry(parent.clone()).or_insert(0);
            *slot = (*slot).max(*ms);
        }
    }
    let young_pin =
        |ms: u64, pin: Option<PinReason>| pin.is_some() && now_ms.saturating_sub(ms) < PIN_KEEP_MS;
    // Pinned bytes count toward LIBRARY_BUDGET (H2): young pins are
    // still never dropped by this pass, but they are no longer free.
    let counted: u64 = all.iter().map(|(_, _, n, _, _, _, _)| *n).sum();
    let mut over = counted.saturating_sub(LIBRARY_BUDGET);
    let protected = |ms: u64, named: bool, pin: Option<PinReason>, parent: &Path| {
        named
            || young_pin(ms, pin)
            || (pin == Some(PinReason::PreSync) && newest_presync.get(parent) == Some(&ms))
    };
    all.sort_by_key(|(trashed, ms, _, _, _, _, _)| (!*trashed, *ms));
    for (_, ms, size, path, named, pin, parent) in &all {
        if over == 0 {
            break;
        }
        if protected(*ms, *named, *pin, parent) {
            continue;
        }
        if crate::vfs::remove_file(path).is_ok() {
            over = over.saturating_sub(*size);
            if let Some(file_name) = path.file_name() {
                let pin_file = path.with_file_name(format!("{}.pin", file_name.to_string_lossy()));
                let _ = crate::vfs::remove_file(&pin_file);
            }
        }
    }
    // Second pass (H2): the pinned sub-cap. Oldest pins beyond
    // PINNED_BUDGET go first — but never a named snapshot, never the
    // newest pre-sync pin of a document, and never a document's only
    // remaining snapshot (the only copy of a sync-deleted note).
    // Counts are taken from what is still on disk after the budget
    // pass above, whose removals are not listed separately.
    let mut snapshots_per_dir: std::collections::BTreeMap<PathBuf, usize> =
        std::collections::BTreeMap::new();
    for (_, _, _, path, _, _, parent) in &all {
        if path.fs_is_file() {
            *snapshots_per_dir.entry(parent.clone()).or_insert(0) += 1;
        }
    }
    let pinned_total: u64 = all
        .iter()
        .filter(|(_, _, _, path, _, pin, _)| pin.is_some() && path.fs_is_file())
        .map(|(_, _, size, _, _, _, _)| *size)
        .sum();
    let mut over_pinned = pinned_total.saturating_sub(PINNED_BUDGET);
    if over_pinned > 0 {
        let mut pins: Vec<&(bool, u64, u64, PathBuf, bool, Option<PinReason>, PathBuf)> = all
            .iter()
            .filter(|(_, _, _, _, named, pin, _)| pin.is_some() && !*named)
            .collect();
        pins.sort_by_key(|(_, ms, _, _, _, _, _)| *ms);
        for (_, ms, size, path, _, pin, parent) in pins {
            if over_pinned == 0 {
                break;
            }
            if snapshots_per_dir.get(parent).copied().unwrap_or(0) <= 1 {
                continue;
            }
            if *pin == Some(PinReason::PreSync) && newest_presync.get(parent) == Some(ms) {
                continue;
            }
            if crate::vfs::remove_file(path).is_ok() {
                over_pinned = over_pinned.saturating_sub(*size);
                if let Some(n) = snapshots_per_dir.get_mut(parent) {
                    *n = n.saturating_sub(1);
                }
                if let Some(file_name) = path.file_name() {
                    let name = file_name.to_string_lossy();
                    let _ = crate::vfs::remove_file(path.with_file_name(format!("{name}.pin")));
                    let _ = crate::vfs::remove_file(path.with_file_name(format!("{name}.name")));
                }
            }
        }
    }
}

/// Follow the document into the 回收站, then back, then away for good.
/// Files are moved one by one so a pre-existing directory is never replaced.
fn move_dir(src: &Path, dst: &Path) {
    if !src.fs_is_dir() {
        return;
    }
    if crate::vfs::create_dir_all(dst).is_err() {
        return;
    }
    let Ok(entries) = crate::vfs::read_dir(src) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if safe_name(&name) || is_label(&name) || is_pin(&name) || is_origin(&name) {
            let _ = crate::vfs::rename(e.path(), dst.join(name.as_ref()));
        }
    }
    let _ = crate::vfs::remove_dir(src);
}

pub fn move_to_trash(internal_dir: &Path, id: &str) {
    move_dir(
        &history_dir(internal_dir).join(id),
        &trash_dir(internal_dir).join(id),
    );
}

/// Move a document's History from one id to another (R2-B1): a sync
/// rename or move the rescan indexed under a fresh (path-derived)
/// id, so the History follows the live note instead of being left
/// behind under the old path's id. Existing snapshots at the target
/// stay; files merge into the target folder.
pub fn move_history(internal_dir: &Path, from: &str, to: &str) {
    if from != to {
        move_dir(
            &history_dir(internal_dir).join(from),
            &history_dir(internal_dir).join(to),
        );
    }
}

pub fn restore_from_trash(internal_dir: &Path, id: &str) {
    move_dir(
        &trash_dir(internal_dir).join(id),
        &history_dir(internal_dir).join(id),
    );
}

pub fn purge(internal_dir: &Path, id: &str) {
    let dir = trash_dir(internal_dir).join(id);
    let Ok(entries) = crate::vfs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if safe_name(&name) || is_label(&name) || is_pin(&name) || is_origin(&name) {
            let _ = crate::vfs::remove_file(e.path());
        }
    }
    let _ = crate::vfs::remove_dir(&dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> PathBuf {
        let d = crate::vfs::temp_dir().join(format!("delu-versions-{}", uuid::Uuid::new_v4()));
        crate::vfs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn forced_snapshots_in_one_millisecond_keep_their_order() {
        let internal_dir = lib();
        let ms = 1_700_000_000_000;
        for i in 0..5 {
            snapshot(
                &internal_dir,
                "a",
                "xml",
                &format!("body {i}"),
                ms,
                20,
                true,
            )
            .unwrap();
        }
        let v = list(&internal_dir, "a", false);
        let bodies: Vec<String> = v
            .iter()
            .map(|x| read(&internal_dir, "a", &x.name, false).unwrap())
            .collect();
        assert_eq!(bodies, ["body 4", "body 3", "body 2", "body 1", "body 0"]);
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn snapshots_are_ordered_deduplicated_and_capped() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        for i in 0..25 {
            let text = format!("body {i}");
            snapshot(
                &internal_dir,
                "a",
                "xml",
                &text,
                base + i * MIN_INTERVAL * 1000,
                20,
                true,
            )
            .unwrap();
        }
        let v = list(&internal_dir, "a", false);
        assert_eq!(v.len(), 20);
        assert_eq!(
            read(&internal_dir, "a", &v[0].name, false).unwrap(),
            "body 24"
        );
        assert_eq!(
            read(&internal_dir, "a", &v[19].name, false).unwrap(),
            "body 5"
        );
        // Same text again: no new file, forced or not.
        snapshot(
            &internal_dir,
            "a",
            "xml",
            "body 24",
            base + 25 * MIN_INTERVAL * 1000,
            20,
            false,
        )
        .unwrap();
        snapshot(
            &internal_dir,
            "a",
            "xml",
            "body 24",
            base + 26 * MIN_INTERVAL * 1000,
            20,
            true,
        )
        .unwrap();
        assert_eq!(list(&internal_dir, "a", false).len(), 20);
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn autosave_throttles_within_the_interval() {
        let internal_dir = lib();
        let ms = 1_700_000_000_000;
        snapshot(&internal_dir, "a", "xml", "one", ms, 20, false).unwrap();
        snapshot(&internal_dir, "a", "xml", "two", ms + 1_000, 20, false).unwrap();
        assert_eq!(list(&internal_dir, "a", false).len(), 1);
        snapshot(
            &internal_dir,
            "a",
            "xml",
            "three",
            ms + MIN_INTERVAL * 1000,
            20,
            false,
        )
        .unwrap();
        assert_eq!(list(&internal_dir, "a", false).len(), 2);
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn history_follows_the_document_through_the_trash() {
        let internal_dir = lib();
        snapshot(
            &internal_dir,
            "a",
            "xml",
            "one",
            1_700_000_000_000,
            20,
            true,
        )
        .unwrap();
        move_to_trash(&internal_dir, "a");
        assert!(list(&internal_dir, "a", false).is_empty());
        assert_eq!(list(&internal_dir, "a", true).len(), 1);
        restore_from_trash(&internal_dir, "a");
        assert_eq!(list(&internal_dir, "a", false).len(), 1);
        move_to_trash(&internal_dir, "a");
        purge(&internal_dir, "a");
        assert!(list(&internal_dir, "a", true).is_empty());
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn names_are_validated_and_limits_clamped() {
        assert!(safe_name("1700000000000-abcd1234.xml"));
        assert!(!safe_name("../index.json"));
        assert!(safe_name("1700000000000-abcd1234.txt"));
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(99), 30);
    }

    #[test]
    fn leftover_temp_files_are_not_snapshots() {
        // M2: an interrupted atomic write leaves `<name>.<uuid>.tmp`
        // (and `<name>.pin.<uuid>.tmp` for a pin). Neither may list as
        // a version, count toward the limit, or read as pinned.
        let internal_dir = lib();
        snapshot(
            &internal_dir,
            "a",
            "md",
            "real",
            1_700_000_000_000,
            20,
            true,
        )
        .unwrap();
        let dir = history_dir(&internal_dir).join("a");
        for name in [
            "1700000001000-abcd1234.md.4f2a9c1e-1111-4111-8111-111111111111.tmp",
            "1700000001000-abcd1234.md.pin.4f2a9c1e-1111-4111-8111-111111111111.tmp",
            "1700000001000-abcd1234.tmp",
        ] {
            assert!(!safe_name(name), "{name}");
            std::fs::write(dir.join(name), b"torn").unwrap();
        }
        let v = list(&internal_dir, "a", false);
        assert_eq!(v.len(), 1, "only the real snapshot lists: {v:?}");
        assert_eq!(read(&internal_dir, "a", &v[0].name, false).unwrap(), "real");
        assert_eq!(pinned_bytes(&internal_dir), 0);
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn labels_stick_to_their_snapshot_and_leave_with_it() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        snapshot(&internal_dir, "a", "xml", "one", base, 2, true).unwrap();
        let v = list(&internal_dir, "a", false);
        assert_eq!(v[0].label, None);
        set_label(&internal_dir, "a", &v[0].name, Some("投稿前"), false).unwrap();
        assert_eq!(
            list(&internal_dir, "a", false)[0].label.as_deref(),
            Some("投稿前")
        );
        // The label is not a snapshot of its own.
        assert_eq!(list(&internal_dir, "a", false).len(), 1);
        // An empty name clears it.
        set_label(&internal_dir, "a", &v[0].name, Some("  "), false).unwrap();
        assert_eq!(list(&internal_dir, "a", false)[0].label, None);
        // A named snapshot stays out of the limit: the unnamed ones go first.
        set_label(&internal_dir, "a", &v[0].name, Some("旧稿"), false).unwrap();
        snapshot(&internal_dir, "a", "xml", "two", base + 1_000_000, 2, true).unwrap();
        snapshot(
            &internal_dir,
            "a",
            "xml",
            "three",
            base + 2_000_000,
            2,
            true,
        )
        .unwrap();
        let v = list(&internal_dir, "a", false);
        assert_eq!(v.len(), 3);
        assert_eq!(v[2].label.as_deref(), Some("旧稿"), "the named one is kept");
        assert!(v[..2].iter().all(|v| v.label.is_none()));
        // Unnamed again: it counts, and the limit takes it with its label file.
        set_label(&internal_dir, "a", &v[2].name, None, false).unwrap();
        snapshot(&internal_dir, "a", "xml", "four", base + 3_000_000, 2, true).unwrap();
        let v = list(&internal_dir, "a", false);
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|v| v.label.is_none()));
        // Trash: both the snapshot and its label follow the document.
        set_label(&internal_dir, "a", &v[0].name, Some("最新"), false).unwrap();
        move_to_trash(&internal_dir, "a");
        assert_eq!(
            list(&internal_dir, "a", true)[0].label.as_deref(),
            Some("最新")
        );
        restore_from_trash(&internal_dir, "a");
        assert_eq!(
            list(&internal_dir, "a", false)[0].label.as_deref(),
            Some("最新")
        );
        move_to_trash(&internal_dir, "a");
        purge(&internal_dir, "a");
        assert!(list(&internal_dir, "a", true).is_empty());
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn presync_snapshot_survives_the_document_limit() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        // The on-device version a sync is about to overwrite.
        snapshot_presync(&internal_dir, "a", "md", b"before sync", base, 2).unwrap();
        // Later autosaves push past the limit of 2.
        for i in 0..5 {
            snapshot(
                &internal_dir,
                "a",
                "md",
                &format!("after {i}"),
                base + (i + 1) * MIN_INTERVAL * 1000,
                2,
                true,
            )
            .unwrap();
        }
        let v = list(&internal_dir, "a", false);
        // The marker file is not a version of its own, and the pre-sync
        // copy outlives the plain limit.
        assert!(
            v.iter()
                .any(|x| read(&internal_dir, "a", &x.name, false).unwrap() == "before sync")
        );
        // Exactly the plain limit (2) plus the pinned pre-sync copy (N2).
        assert_eq!(v.len(), 3, "2 plain + 1 pre-sync pin: {v:?}");
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn presync_snapshot_deduplicates_and_marks_the_newest() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        snapshot(&internal_dir, "a", "md", "same bytes", base, 20, true).unwrap();
        let out =
            snapshot_presync(&internal_dir, "a", "md", b"same bytes", base + 1_000, 20).unwrap();
        assert_eq!(out, SnapshotOutcome::AlreadyNewest);
        assert_eq!(list(&internal_dir, "a", false).len(), 1);
        // Marked now: it survives the limit like any pre-sync snapshot.
        for i in 0..3 {
            snapshot(
                &internal_dir,
                "a",
                "md",
                &format!("later {i}"),
                base + (i + 2) * MIN_INTERVAL * 1000,
                1,
                true,
            )
            .unwrap();
        }
        let v = list(&internal_dir, "a", false);
        assert!(
            v.iter()
                .any(|x| read(&internal_dir, "a", &x.name, false).unwrap() == "same bytes")
        );
        // Empty bytes lose nothing and write nothing.
        assert_eq!(
            snapshot_presync(&internal_dir, "a", "md", b"", base + 9_000_000, 20).unwrap(),
            SnapshotOutcome::Empty
        );
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn presync_keeps_a_sidecar_extension_and_name_rules() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        let out = snapshot_presync(
            &internal_dir,
            "p-0123456789abcdef",
            "jsonl",
            b"{\"event\":1}\n",
            base,
            20,
        )
        .unwrap();
        assert_eq!(out, SnapshotOutcome::Written);
        let v = list(&internal_dir, "p-0123456789abcdef", false);
        assert_eq!(v.len(), 1);
        assert_eq!(
            read_bytes(&internal_dir, "p-0123456789abcdef", &v[0].name, false).unwrap(),
            b"{\"event\":1}\n"
        );
        // Sidecar files of a snapshot are not snapshots themselves.
        assert!(safe_name("1700000000000-abcd1234.jsonl"));
        assert!(!safe_name("1700000000000-abcd1234.md.name"));
        assert!(!safe_name("1700000000000-abcd1234.md.pin"));
        assert!(!safe_name("../index.json"));
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn derived_id_snapshots_record_their_path_and_restore_to_it() {
        let internal_dir = lib();
        let root = crate::vfs::temp_dir().join(format!("delu-origin-{}", uuid::Uuid::new_v4()));
        crate::vfs::create_dir_all(&root).unwrap();
        let id = "p-0123456789abcdef";
        let origin = ".delu/annotations/abc.jsonl";
        snapshot_presync(
            &internal_dir,
            id,
            "jsonl",
            b"{\"event\":1}\n",
            1_700_000_000_000,
            20,
        )
        .unwrap();
        set_origin_path(&internal_dir, id, origin).unwrap();
        // The origin file is not a version of its own.
        assert_eq!(list(&internal_dir, id, false).len(), 1);
        assert_eq!(
            origin_path(&internal_dir, id, false).as_deref(),
            Some(origin)
        );
        let listed = path_snapshots(&internal_dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, origin);
        assert_eq!(listed[0].versions.len(), 1);
        // Restore writes the newest snapshot back at its path.
        let dest = restore_origin_snapshot(&internal_dir, id, false, None, &root).unwrap();
        assert_eq!(dest, root.join(origin));
        assert_eq!(std::fs::read(&dest).unwrap(), b"{\"event\":1}\n");
        // The origin follows the folder into the Trash and back.
        move_to_trash(&internal_dir, id);
        assert_eq!(
            origin_path(&internal_dir, id, true).as_deref(),
            Some(origin)
        );
        assert!(path_snapshots(&internal_dir)[0].trashed);
        restore_from_trash(&internal_dir, id);
        assert_eq!(
            origin_path(&internal_dir, id, false).as_deref(),
            Some(origin)
        );
        // An origin that escapes the library is refused, on write and
        // on restore (a tampered path.txt reads as no origin).
        assert!(set_origin_path(&internal_dir, id, "../escape.jsonl").is_err());
        std::fs::write(
            history_dir(&internal_dir).join(id).join(ORIGIN_NAME),
            "../escape.jsonl",
        )
        .unwrap();
        assert_eq!(origin_path(&internal_dir, id, false), None);
        assert!(restore_origin_snapshot(&internal_dir, id, false, None, &root).is_err());
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn budget_pruning_keeps_the_presync_copy() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        snapshot_presync(&internal_dir, "a", "md", b"only copy", base, 20).unwrap();
        // Another document's history pushes the library over budget (a
        // sparse file keeps the test light; pruning reads sizes only).
        let filler_dir = history_dir(&internal_dir).join("b");
        crate::vfs::create_dir_all(&filler_dir).unwrap();
        let filler = filler_dir.join("1700000001000-abcd1234.md");
        let file = std::fs::File::create(&filler).unwrap();
        file.set_len(LIBRARY_BUDGET + 1).unwrap();
        fit_budget(&internal_dir, base);
        let v = list(&internal_dir, "a", false);
        assert_eq!(v.len(), 1);
        assert_eq!(
            read(&internal_dir, "a", &v[0].name, false).unwrap(),
            "only copy"
        );
        assert!(list(&internal_dir, "b", false).is_empty());
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn presync_pins_demote_within_the_throttle_gap_but_keep_the_copy() {
        // R2-H1: within the gap only the pin goes; the copy stays as
        // an ordinary version, exactly as main kept these pre-images.
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        let texts = |id: &str| -> Vec<String> {
            list(&internal_dir, id, false)
                .iter()
                .map(|v| read(&internal_dir, id, &v.name, false).unwrap())
                .collect()
        };
        let pinned_texts = |id: &str| -> Vec<String> {
            list(&internal_dir, id, false)
                .iter()
                .filter(|v| {
                    history_dir(&internal_dir)
                        .join(id)
                        .join(format!("{}.pin", v.name))
                        .fs_is_file()
                })
                .map(|v| read(&internal_dir, id, &v.name, false).unwrap())
                .collect()
        };
        snapshot_presync(&internal_dir, "a", "md", b"round one", base, 20).unwrap();
        // A second sync round ten minutes later: within the gap the
        // first copy is demoted to a plain version, not deleted.
        snapshot_presync(
            &internal_dir,
            "a",
            "md",
            b"round two",
            base + 10 * 60 * 1000,
            20,
        )
        .unwrap();
        assert_eq!(
            texts("a"),
            ["round two", "round one"],
            "the copy survives demotion"
        );
        assert_eq!(
            pinned_texts("a"),
            ["round two"],
            "only the newest stays pinned"
        );
        // Two hours on the gap has passed for round two; round one
        // stays a plain version beside the two pins.
        snapshot_presync(
            &internal_dir,
            "a",
            "md",
            b"round three",
            base + 2 * 60 * 60 * 1000,
            20,
        )
        .unwrap();
        assert_eq!(texts("a"), ["round three", "round two", "round one"]);
        assert_eq!(pinned_texts("a"), ["round three", "round two"]);
        // Demoted copies still obey the ordinary per-note limit: at
        // limit 1 a third burst pin pushes the oldest plain copy out.
        snapshot_presync(&internal_dir, "b", "md", b"b one", base, 1).unwrap();
        snapshot_presync(&internal_dir, "b", "md", b"b two", base + 10 * 60 * 1000, 1).unwrap();
        snapshot_presync(
            &internal_dir,
            "b",
            "md",
            b"b three",
            base + 20 * 60 * 1000,
            1,
        )
        .unwrap();
        assert_eq!(
            texts("b"),
            ["b three", "b two"],
            "the ordinary limit still applies"
        );
        assert_eq!(pinned_texts("b"), ["b three"]);
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn pinned_bytes_are_capped_oldest_first_but_never_the_only_copy() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        let hour = 60 * 60 * 1000u64;
        // Four hourly pre-sync pins of ~20 MiB each (sparse): 80 MiB
        // of pins over the 50 MiB sub-cap.
        for i in 0..4u64 {
            snapshot_presync(
                &internal_dir,
                "a",
                "md",
                format!("pin {i}").as_bytes(),
                base + i * hour,
                20,
            )
            .unwrap();
        }
        for v in list(&internal_dir, "a", false) {
            std::fs::File::options()
                .write(true)
                .open(history_dir(&internal_dir).join("a").join(&v.name))
                .unwrap()
                .set_len(20 << 20)
                .unwrap();
        }
        assert_eq!(pinned_bytes(&internal_dir), 80 << 20);
        fit_budget(&internal_dir, base + 4 * hour);
        let kept: Vec<String> = list(&internal_dir, "a", false)
            .iter()
            .map(|v| {
                read(&internal_dir, "a", &v.name, false)
                    .unwrap()
                    .split('\0')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect();
        assert_eq!(
            kept,
            ["pin 3", "pin 2"],
            "oldest pins beyond the cap go first"
        );
        assert!(pinned_bytes(&internal_dir) <= PINNED_BUDGET);
        // A document whose only snapshot is one huge pre-sync pin: the
        // only copy of a sync-deleted note is never dropped for the cap.
        snapshot_presync(
            &internal_dir,
            "only",
            "md",
            b"only copy",
            base + 4 * hour,
            20,
        )
        .unwrap();
        let only = list(&internal_dir, "only", false);
        std::fs::File::options()
            .write(true)
            .open(history_dir(&internal_dir).join("only").join(&only[0].name))
            .unwrap()
            .set_len(60 << 20)
            .unwrap();
        fit_budget(&internal_dir, base + 4 * hour);
        assert!(
            read(
                &internal_dir,
                "only",
                &list(&internal_dir, "only", false)[0].name,
                false
            )
            .unwrap()
            .starts_with("only copy"),
            "the only copy survives the cap"
        );
        assert_eq!(
            list(&internal_dir, "a", false).len(),
            1,
            "the excess came from a's older pin instead"
        );
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn a_future_stamped_pin_does_not_expire_every_pin() {
        // M1: `now_ms` is an input. One snapshot stamped 100 days in
        // the future (a device clock once wrong) must not make every
        // real pin look older than PIN_KEEP_MS under budget pressure.
        let internal_dir = lib();
        let base = 1_700_000_000_000u64;
        let day = 24 * 60 * 60 * 1000u64;
        snapshot_presync(
            &internal_dir,
            "a",
            "md",
            b"ten days old",
            base - 10 * day,
            20,
        )
        .unwrap();
        snapshot_presync(
            &internal_dir,
            "b",
            "md",
            b"from the future",
            base + 100 * day,
            20,
        )
        .unwrap();
        // A plain filler pushes the library over budget.
        snapshot(&internal_dir, "c", "md", "filler", base, 20, true).unwrap();
        let filler = list(&internal_dir, "c", false);
        std::fs::File::options()
            .write(true)
            .open(history_dir(&internal_dir).join("c").join(&filler[0].name))
            .unwrap()
            .set_len(LIBRARY_BUDGET + 1)
            .unwrap();
        fit_budget(&internal_dir, base);
        assert_eq!(
            list(&internal_dir, "a", false).len(),
            1,
            "the ten-day-old pin is young at now and survives"
        );
        assert_eq!(
            read(
                &internal_dir,
                "a",
                &list(&internal_dir, "a", false)[0].name,
                false
            )
            .unwrap(),
            "ten days old"
        );
        assert_eq!(
            list(&internal_dir, "b", false).len(),
            1,
            "the future pin survives"
        );
        assert!(
            list(&internal_dir, "c", false).is_empty(),
            "the filler took the pressure"
        );
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn expired_pins_drop_but_the_newest_presync_pin_stays() {
        // N2/shape of M1: at a `now` past PIN_KEEP_MS, an expired pin
        // drops in both passes while the newest pre-sync pin stays.
        let internal_dir = lib();
        let base = 1_700_000_000_000u64;
        let day = 24 * 60 * 60 * 1000u64;
        let hour = 60 * 60 * 1000u64;
        // trim (per-document): an Overwritten pin rescued at `base`
        // expires once a later snapshot is taken 40 days on.
        snapshot_pinned(
            &internal_dir,
            "a",
            "md",
            b"rescued",
            base,
            20,
            PinReason::Overwritten,
        )
        .unwrap();
        snapshot(&internal_dir, "a", "md", "later", base + 40 * day, 20, true).unwrap();
        assert_eq!(
            list(&internal_dir, "a", false)
                .iter()
                .filter(|v| read(&internal_dir, "a", &v.name, false).unwrap() == "rescued")
                .count(),
            0,
            "the expired Overwritten pin dropped in trim"
        );
        // trim_library: two pre-sync pins (throttle-spaced), both past
        // the window at `now`; the older drops under budget pressure,
        // the newest pre-sync pin stays.
        snapshot_presync(&internal_dir, "b", "md", b"old pin", base, 20).unwrap();
        snapshot_presync(&internal_dir, "b", "md", b"new pin", base + 2 * hour, 20).unwrap();
        // The filler is stamped after both pins, so the expired older
        // pin is the oldest candidate and drops first.
        snapshot(
            &internal_dir,
            "c",
            "md",
            "filler",
            base + 3 * hour,
            20,
            true,
        )
        .unwrap();
        let filler = list(&internal_dir, "c", false);
        std::fs::File::options()
            .write(true)
            .open(history_dir(&internal_dir).join("c").join(&filler[0].name))
            .unwrap()
            .set_len(LIBRARY_BUDGET + 1)
            .unwrap();
        fit_budget(&internal_dir, base + 40 * day);
        let kept: Vec<String> = list(&internal_dir, "b", false)
            .iter()
            .map(|v| read(&internal_dir, "b", &v.name, false).unwrap())
            .collect();
        assert_eq!(kept, ["new pin"], "expired older pin dropped, newest stays");
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }

    #[test]
    fn overwritten_pins_release_when_history_opens_but_presync_pins_stay() {
        let internal_dir = lib();
        let base = 1_700_000_000_000;
        // Text an outside program overwrote (the M4 rescue), pinned.
        snapshot_pinned(
            &internal_dir,
            "a",
            "md",
            b"rescued text",
            base,
            1,
            PinReason::Overwritten,
        )
        .unwrap();
        // A pre-sync pin on another document, same behaviour expected
        // to differ: it is never released early.
        snapshot_presync(&internal_dir, "b", "md", b"before sync", base, 1).unwrap();
        // Later saves push both past their limit of 1.
        for i in 0..3 {
            snapshot(
                &internal_dir,
                "a",
                "md",
                &format!("later a{i}"),
                base + (i + 1) * MIN_INTERVAL * 1000,
                1,
                true,
            )
            .unwrap();
            snapshot(
                &internal_dir,
                "b",
                "md",
                &format!("later b{i}"),
                base + (i + 1) * MIN_INTERVAL * 1000,
                1,
                true,
            )
            .unwrap();
        }
        let has = |id: &str, text: &str| {
            list(&internal_dir, id, false)
                .iter()
                .any(|x| read(&internal_dir, id, &x.name, false).unwrap() == text)
        };
        assert!(has("a", "rescued text"), "pinned rescued text survives");
        assert!(has("b", "before sync"), "pinned pre-sync text survives");
        assert_eq!(
            pinned_bytes(&internal_dir),
            "rescued text".len() as u64 + "before sync".len() as u64
        );
        // Opening History releases Overwritten pins only.
        unpin_for_doc(&internal_dir, "a");
        unpin_for_doc(&internal_dir, "b");
        snapshot(
            &internal_dir,
            "a",
            "md",
            "later a3",
            base + 4 * MIN_INTERVAL * 1000,
            1,
            true,
        )
        .unwrap();
        snapshot(
            &internal_dir,
            "b",
            "md",
            "later b3",
            base + 4 * MIN_INTERVAL * 1000,
            1,
            true,
        )
        .unwrap();
        assert!(
            !has("a", "rescued text"),
            "released: ordinary limit applies"
        );
        assert!(has("b", "before sync"), "pre-sync pin keeps its window");
        crate::vfs::remove_dir_all(&internal_dir).unwrap();
    }
}
