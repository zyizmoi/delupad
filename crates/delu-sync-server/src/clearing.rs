//! Clearing old versions (`docs/spec/sync-clearing.md` section 3).
//!
//! Only the bytes of files are ever cleared: never a list, a summary, a root or
//! a key record, which pairing, recovery and a new device read however old they
//! are. A file goes when every device waited for has said it does not need it
//! and [`CLEAR_AFTER_MS`] has passed since the last of them first said so. A
//! device that has named something before and was not heard from for
//! [`AWAY_AFTER_MS`] is not waited for. Whatever is unknown keeps the file.
//!
//! The rule is here once; a [`Store`] only keeps and drops rows.

use std::collections::{HashMap, HashSet};

use delu_crypt::{BlobId, Kind, VaultId};

use crate::store::{BlobState, Store, StoreError};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long after the last device named a file it is kept.
const CLEAR_AFTER_MS: i64 = 7 * DAY_MS;
/// A device not heard from for longer is not waited for.
const AWAY_AFTER_MS: i64 = 30 * DAY_MS;
/// The least time between two runs of clearing.
const CLEAR_EVERY_MS: i64 = 60 * 60 * 1000;
/// The most files one run clears, so that a day's runs stay well inside
/// Cloudflare's rows written.
const MAX_CLEARED_AT_ONCE: usize = 500;
/// The most ids one `POST …/unneeded` may name.
pub(crate) const MAX_UNNEEDED_IDS: usize = 2000;

/// Whether an object of this envelope kind is ever cleared.
fn may_go(kind: u8) -> bool {
    kind == Kind::DataBlob.byte()
}

/// Keeps what `device` names as no longer needed. Ids that are not of a file the
/// library holds are ignored, and a request left with none keeps nothing.
pub(crate) fn name<S: Store>(
    store: &mut S,
    vault: VaultId,
    device: &[u8; 16],
    ids: Vec<BlobId>,
    now_ms: i64,
) -> Result<(), StoreError> {
    let mut seen = HashSet::new();
    let held: Vec<BlobId> = ids
        .into_iter()
        .filter(|id| seen.insert(*id))
        .filter(|id| {
            matches!(
                store.blob_state(&vault, id),
                Some(BlobState::Stored { kind, .. }) if may_go(kind)
            )
        })
        .collect();
    if held.is_empty() {
        return Ok(());
    }
    store.add_naming(&vault, device, now_ms, &held)
}

/// Writes down that `device` read the feed, once a day.
pub(crate) fn heard<S: Store>(
    store: &mut S,
    vault: VaultId,
    device: &[u8; 16],
    now_ms: i64,
) -> Result<(), StoreError> {
    store.set_heard(&vault, device, now_ms.div_euclid(DAY_MS))
}

/// Runs clearing when it is due, and returns how many files went. The
/// adapter's transaction around the request makes it all or nothing.
pub(crate) fn clear<S: Store>(
    store: &mut S,
    vault: VaultId,
    now_ms: i64,
) -> Result<usize, StoreError> {
    if let Some(last) = store.cleared_at(&vault) {
        // A clock that went back: nothing goes, and the wait starts from here.
        if last > now_ms {
            store.set_cleared_at(&vault, now_ms)?;
            return Ok(0);
        }
        if now_ms.saturating_sub(last) < CLEAR_EVERY_MS {
            return Ok(0);
        }
    }
    store.set_cleared_at(&vault, now_ms)?;

    let namings = store.namings(&vault);
    let devices: Vec<[u8; 16]> = store
        .devices(&vault)
        .iter()
        .map(|device| device.fingerprint)
        .collect();
    // Per device: what it named and when it first did, and when it was last
    // heard from if it has named anything.
    let mut named: Vec<HashMap<BlobId, i64>> = vec![HashMap::new(); devices.len()];
    let mut heard: Vec<Option<i64>> = vec![None; devices.len()];
    for naming in &namings {
        let Some(at) = devices.iter().position(|device| *device == naming.device) else {
            continue;
        };
        heard[at] = heard[at].max(Some(naming.at_ms));
        for id in &naming.ids {
            let first = named[at].entry(*id).or_insert(naming.at_ms);
            *first = (*first).min(naming.at_ms);
        }
    }
    for (device, day) in store.heard_days(&vault) {
        if let Some(at) = devices.iter().position(|known| *known == device)
            && let Some(last) = heard[at]
        {
            // Any time in that day, so its end.
            let end = day.saturating_add(1).saturating_mul(DAY_MS) - 1;
            heard[at] = Some(last.max(end));
        }
    }
    let away: Vec<bool> = heard
        .iter()
        .map(|last| last.is_some_and(|last| now_ms.saturating_sub(last) > AWAY_AFTER_MS))
        .collect();

    let files = store.stored_files(&vault);
    let mut held: HashSet<BlobId> = files.iter().copied().collect();
    let due = |id: &BlobId| {
        let mut latest = None;
        for (at, named) in named.iter().enumerate() {
            match named.get(id) {
                Some(first) => latest = latest.max(Some(*first)),
                None if away[at] => {}
                None => return false,
            }
        }
        latest.is_some_and(|latest| now_ms.saturating_sub(latest) >= CLEAR_AFTER_MS)
    };
    let going: Vec<BlobId> = files
        .into_iter()
        .filter(due)
        .take(MAX_CLEARED_AT_ONCE)
        .collect();
    for id in &going {
        store.drop_file(&vault, *id)?;
        held.remove(id);
    }
    // A row with nothing left to name goes, but for a device's newest: that one
    // says it has named something before.
    let mut kept_newest = HashSet::new();
    for naming in namings.iter().rev() {
        if !kept_newest.insert(naming.device) && !naming.ids.iter().any(|id| held.contains(id)) {
            store.delete_naming(&vault, naming.key)?;
        }
    }
    Ok(going.len())
}
