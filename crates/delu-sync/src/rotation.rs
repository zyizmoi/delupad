//! Key epochs (§7.2 "Removing a device"): following the server's key records
//! and making one. Rounds, recovery, approving a device and Merge and sync all
//! reach the newest key through [`Client::follow_keys`].
//!
//! A record that carries a key to take is believed only if it opens: it is
//! signed by a device named in a list sealed under a key already held, it
//! carries the previous key sealed under the new one, and its confirmation tag
//! is the new key's. One of an epoch already held is believed by that tag
//! alone. Each record names the hash of the one before, so an older one cannot
//! be swapped. Nothing is saved until the whole chain has opened.

use std::collections::BTreeMap;

use delu_crypt::{
    BlobId, HistoryRoot, KeyChainLink, KeyRecord, Kind, Reader, Recipient, VaultId, VaultKey,
    b64_encode, device_fingerprint_text, hex_decode, open_key_chain_link, parse_header,
    seal_key_record, sha256_hex, verify_change,
};
use delu_ports::{HttpMethod, RandomSource};
use x25519_dalek::StaticSecret;

use crate::client::{Client, ClientError, RemovedDevice, VaultSession, b64_decode, decode_array};
use crate::entry;
use crate::graph::{KeyTrust, add_listed};
use crate::manifest::{RosterEntry, SnapshotManifest};

/// What to follow from.
pub(crate) struct Follow<'a> {
    /// The feed number the device lists are read after.
    pub since: &'a str,
    /// Devices already named in lists this device has opened.
    pub known: &'a [RosterEntry],
    /// Carry on from a server that went back (only on the person's word):
    /// step back to the last key both hold instead of refusing.
    pub rewind: bool,
    /// Open the records with the recovery secret instead of this device's.
    pub recovery: Option<&'a StaticSecret>,
}

/// The keys the server's records lead to, not yet saved.
#[derive(Debug)]
pub(crate) struct Keys {
    pub epoch: u16,
    pub key: VaultKey,
    /// The previous-key links of epochs 2 to `epoch`.
    pub links: Vec<KeyChainLink>,
    /// SHA-256 hex of the record that started `epoch`.
    pub record: Option<String>,
    /// Every fingerprint the server's records removed, as text.
    pub removed: Vec<String>,
    /// Devices named in the lists read on the way.
    pub listed: Vec<RosterEntry>,
    /// What the records say about whose changes count.
    pub trust: KeyTrust,
    /// Devices this one took for removed on a record the server no longer
    /// holds, which changed the key in the history it holds now.
    pub retracted: Vec<String>,
    /// The names devices give themselves, in lists they signed: fingerprint
    /// and name, oldest list first.
    pub self_named: Vec<(String, String)>,
    /// See [`VaultSession::newer_missing`].
    pub newer_missing: bool,
}

impl Keys {
    /// The keys `session` holds, with nothing newly read.
    pub(crate) fn of(session: &VaultSession) -> Self {
        Self {
            epoch: session.epoch,
            key: session.vault_key.clone(),
            links: session.links.clone(),
            record: session.record.clone(),
            removed: Vec::new(),
            listed: Vec::new(),
            trust: session.trust.clone(),
            retracted: Vec::new(),
            self_named: Vec::new(),
            newer_missing: session.newer_missing,
        }
    }

    /// The removals the records name, under the names the lists gave them.
    pub(crate) fn removed_names(&self, session: &VaultSession) -> Vec<RemovedDevice> {
        self.removed
            .iter()
            .map(|fingerprint| RemovedDevice {
                fingerprint: fingerprint.clone(),
                name: self
                    .listed
                    .iter()
                    .chain(&session.roster)
                    .rev()
                    .find(|r| r.fingerprint == *fingerprint)
                    .map_or_else(String::new, |r| r.name.clone()),
            })
            .collect()
    }
}

/// A device list as stored: a sealed snapshot manifest, its id and who
/// signed it.
struct SealedList {
    blob_id: BlobId,
    epoch: u16,
    signer: String,
    sealed: Vec<u8>,
}

/// The most bytes of key records a device reads: room for two hundred removals
/// of the largest a server takes, and for tens of thousands of ordinary ones.
const MAX_KEY_RECORD_BYTES: usize = 32 * 1024 * 1024;

/// Adds the record of one row to those read, after checking it follows them.
fn take_record(
    out: &mut Vec<(KeyRecord, String)>,
    read: &mut usize,
    row: &serde_json::Value,
) -> Result<(), ClientError> {
    let text = row["record"].as_str().ok_or(ClientError::BadResponse)?;
    let bytes = b64_decode(text)?;
    // A server can make records without end, each naming the one before it.
    *read += bytes.len();
    if *read > MAX_KEY_RECORD_BYTES {
        return Err(ClientError::BadResponse);
    }
    let record = KeyRecord::parse(&bytes)?;
    let epoch = u64::try_from(out.len() + 2).map_err(|_| ClientError::BadResponse)?;
    if u64::from(record.epoch()) != epoch || row["epoch"].as_u64() != Some(epoch) {
        return Err(ClientError::BadResponse);
    }
    // Each record names the one before it.
    if record.previous() != &record_hash(out.last().map(|(_, hash)| hash.as_str()))? {
        return Err(rejected_epoch());
    }
    out.push((record, sha256_hex(&bytes)));
    Ok(())
}

/// Takes the name a list's signer gives itself.
fn note_self_named(names: &mut Vec<(String, String)>, list: &SealedList, roster: &[RosterEntry]) {
    for entry in roster {
        if signer_of(entry).is_some_and(|(fingerprint, _)| fingerprint == list.signer) {
            names.push((list.signer.clone(), entry.name.clone()));
        }
    }
}

/// A record's hash as the bytes a later one names it by; zeros for none.
fn record_hash(hex: Option<&str>) -> Result<[u8; 32], ClientError> {
    let Some(hex) = hex else {
        return Ok([0; 32]);
    };
    <[u8; 32]>::try_from(hex_decode(hex)?.as_slice()).map_err(|_| ClientError::BadResponse)
}

fn rejected_epoch() -> ClientError {
    ClientError::Crypto(delu_crypt::Error::Authentication)
}

impl<R: RandomSource + Send> Client<'_, R> {
    /// Reads the server's key records and returns the keys they lead to from
    /// `session`. Saves nothing and leaves `session` alone.
    ///
    /// # Errors
    /// [`ClientError::Rollback`] when the server holds an older key than this
    /// device or another record for the same epoch; [`ClientError::Crypto`]
    /// when a record does not open ([`delu_crypt::Error::NotWrapped`] when it
    /// holds no key for this device); transport errors.
    pub(crate) async fn follow_keys(
        &mut self,
        session: &VaultSession,
        follow: Follow<'_>,
    ) -> Result<Keys, ClientError> {
        // A removal can land between reading the records and reading the
        // lists, which then holds a list of an epoch no record names.
        if let Some(keys) = self.follow_once(session, &follow, false).await? {
            return Ok(keys);
        }
        self.follow_once(session, &follow, true)
            .await?
            .ok_or_else(rejected_epoch)
    }

    /// One reading of the records and lists; `None` when a list is newer than
    /// the records read. A recovery passes over such a list the second time
    /// (`again`): a device with an old key can write one, and it must not stop
    /// the recovery key.
    // Reason: the checks on a record read best in the order they run.
    #[allow(clippy::too_many_lines)]
    async fn follow_once(
        &mut self,
        session: &VaultSession,
        follow: &Follow<'_>,
        again: bool,
    ) -> Result<Option<Keys>, ClientError> {
        let vault_id = session.vault_id;
        // Recovering, a record that does not open ends the reading there; to
        // any other device it is a refusal.
        let recovering = follow.recovery.is_some();
        let (records, mut newer_missing) = self.key_records(session, recovering).await?;
        let mut server_epoch =
            u16::try_from(records.len() + 1).map_err(|_| ClientError::BadResponse)?;

        // The newest epoch both sides hold the same key for.
        let mut common = session.epoch.min(server_epoch);
        for (epoch, link) in (2u16..).zip(&session.links) {
            if epoch > common {
                break;
            }
            if record_at(&records, epoch).is_none_or(|(record, _)| record.link() != link) {
                common = epoch - 1;
                break;
            }
        }
        // A device that has only its newest key (just paired) walks back
        // through the links, each of which opens under the key above it.
        let mut links = session.links.clone();
        if links.len() + 1 < usize::from(session.epoch) {
            if server_epoch < session.epoch {
                return Err(ClientError::Rollback);
            }
            let mut key = session.vault_key.clone();
            let mut below = Vec::new();
            for epoch in (2..=session.epoch).rev() {
                let (record, _) = record_at(&records, epoch).ok_or(ClientError::BadResponse)?;
                key = open_key_chain_link(&key, epoch, record.link(), vault_id)
                    .map_err(|_| ClientError::Rollback)?;
                below.push(record.link().clone());
            }
            below.reverse();
            links = below;
        }
        // Another record for this device's own epoch is not the one it took
        // its key from, whatever link it carries.
        if common == session.epoch
            && let Some(seen) = &session.record
            && record_at(&records, common).is_none_or(|(_, hash)| hash != seen)
        {
            common = common.saturating_sub(1);
        }
        if common < session.epoch && !follow.rewind {
            return Err(ClientError::Rollback);
        }
        let mut key = delu_crypt::open_vault_key_at_epoch(
            &session.vault_key,
            session.epoch,
            &links,
            vault_id,
            common,
        )?;
        links.truncate(usize::from(common.saturating_sub(1)));

        let hash_at = |epoch| record_at(&records, epoch).map(|(_, hash)| hash.clone());
        let mut newest = hash_at(server_epoch);
        let mut trust = session.trust.clone();
        // Nothing to take: the records are not read for anything else.
        if !recovering
            && !follow.rewind
            && server_epoch == session.epoch
            && links == session.links
            && newest == session.record
        {
            return Ok(Some(Keys {
                epoch: server_epoch,
                key,
                links,
                record: newest,
                removed: Vec::new(),
                listed: Vec::new(),
                trust,
                retracted: Vec::new(),
                self_named: Vec::new(),
                newer_missing,
            }));
        }
        if follow.rewind {
            // What the server holds now replaces what the lost records said
            // about its history; nobody removed comes back.
            trust.history = None;
        }

        let mut listed = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        // A removed device never hands out a key again, even when a server
        // that went back has lost the record that says so.
        let mut barred: Vec<String> = self
            .removed_devices(vault_id)
            .await?
            .into_iter()
            .map(|device| device.fingerprint)
            .collect();
        // Carrying on from a server that went back: a removal this device only
        // read, in the history that server lost, does not bar the key of a
        // device the server's own records show changing it. One the person
        // made here still does.
        // Which of them it made itself is read from the records it has taken,
        // each signed with its own key.
        let heard: Vec<String> = if follow.rewind {
            barred
                .iter()
                .filter(|fingerprint| {
                    decode_array::<16>(fingerprint).map_or(true, |fp| !trust.made.contains(&fp))
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let mut retracted: Vec<String> = Vec::new();
        let mut self_named: Vec<(String, String)> = Vec::new();
        // A recovering device has no list yet, whatever the epoch.
        if server_epoch > 1 || recovering {
            let own = session.identity.fingerprint();
            let (reader, secret) = match follow.recovery {
                Some(secret) => (Reader::Recovery, secret),
                None => (Reader::Device(own), &session.identity.x_secret),
            };
            // The keys of the epochs passed, to open their lists.
            let mut keys = vec![key.clone()];
            for epoch in (1..common).rev() {
                keys.push(delu_crypt::open_vault_key_at_epoch(
                    &key, common, &links, vault_id, epoch,
                )?);
            }
            keys.reverse();
            // One list in memory at a time. One under a key still to come is
            // fetched again when that key is here.
            let mut later: Vec<(u16, BlobId)> = Vec::new();
            for blob_id in self.list_ids(session, follow.since, recovering).await? {
                let Some(list) = self.fetch_list(session, blob_id).await? else {
                    continue;
                };
                // No key is numbered 0.
                if recovering && list.epoch == 0 {
                    continue;
                }
                if list.epoch > server_epoch {
                    if newer_missing || recovering && again {
                        continue;
                    }
                    return Ok(None);
                }
                if list.epoch > common {
                    later.push((list.epoch, blob_id));
                } else if !barred.contains(&list.signer) {
                    let roster = open_list(vault_id, &keys, &list)?;
                    note_self_named(&mut self_named, &list, &roster);
                    add_listed(&mut listed, roster);
                }
            }
            // Cut short, `server_epoch` steps back; the walk ends there too.
            let last = server_epoch;
            for epoch in 2..=last {
                let (record, _) = record_at(&records, epoch).ok_or(ClientError::BadResponse)?;
                if epoch > common {
                    // The lists a server that went back shows now can name
                    // anyone, so carrying on from it takes a key only from a
                    // device this one knew before.
                    let shown = (!follow.rewind).then_some(&listed);
                    let trusted: Vec<[u8; 32]> = follow
                        .known
                        .iter()
                        .chain(&session.roster)
                        .chain(shown.into_iter().flatten())
                        .filter_map(signer_of)
                        .filter(|(fingerprint, _)| {
                            !removed.contains(fingerprint) && !barred.contains(fingerprint)
                        })
                        .map(|(_, ed)| ed)
                        // Recovering, this device is new: it has signed
                        // nothing, so its own entry vouches for no record.
                        .filter(|ed| follow.recovery.is_none() || *ed != session.identity.ed_pub())
                        .collect();
                    // A device's fingerprint is made from its signing key,
                    // so a list naming it cannot give it another.
                    let mut trusted = trusted;
                    trusted.extend(
                        follow
                            .known
                            .iter()
                            .chain(&session.roster)
                            .chain(&listed)
                            .filter_map(signer_of)
                            .filter(|(fingerprint, _)| {
                                heard.contains(fingerprint) && !removed.contains(fingerprint)
                            })
                            .map(|(_, ed)| ed),
                    );
                    // While the change a Recover owes is not made, only a
                    // kept device or this one hands out the next key, and only
                    // to those: a kept one that was told nothing can be led to
                    // wrap it to a thief (§7.2).
                    if let Some(choice) = &session.recover {
                        let own = delu_crypt::device_fingerprint(&session.identity.ed_pub());
                        let allowed: Vec<[u8; 16]> = choice
                            .stays
                            .iter()
                            .filter_map(entry_fingerprint)
                            .map(|(fingerprint, _)| fingerprint)
                            .chain([own])
                            .collect();
                        if !record.members().all(|member| allowed.contains(&member)) {
                            return Err(ClientError::RecoveredElsewhere);
                        }
                        trusted = choice
                            .stays
                            .iter()
                            .filter_map(signer_of)
                            .filter(|(fingerprint, _)| {
                                !removed.contains(fingerprint) && !barred.contains(fingerprint)
                            })
                            .map(|(_, ed)| ed)
                            .chain([session.identity.ed_pub()])
                            .collect();
                    }
                    key = match record.open(vault_id, epoch, &trusted, &key, reader, secret) {
                        Ok(key) => key,
                        Err(delu_crypt::Error::BadSignature) if follow.rewind => {
                            let named: Vec<[u8; 32]> = listed
                                .iter()
                                .filter_map(signer_of)
                                .filter(|(fp, _)| !removed.contains(fp) && !barred.contains(fp))
                                .map(|(_, ed)| ed)
                                .collect();
                            return Err(if record.signed_by(vault_id, &named) {
                                ClientError::UnfamiliarSigner
                            } else {
                                delu_crypt::Error::BadSignature.into()
                            });
                        }
                        Err(delu_crypt::Error::BadSignature) if session.recover.is_some() => {
                            return Err(ClientError::RecoveredElsewhere);
                        }
                        Err(_) if recovering => {
                            newer_missing = true;
                            server_epoch = epoch - 1;
                            newest = hash_at(server_epoch);
                            break;
                        }
                        Err(error) => return Err(error.into()),
                    };
                    links.push(record.link().clone());
                    keys.push(key.clone());
                    let signer = b64_encode(&record.signer());
                    if heard.contains(&signer) && !removed.contains(&signer) {
                        barred.retain(|fingerprint| *fingerprint != signer);
                        trust.removed.remove(&record.signer());
                        retracted.push(signer);
                    }
                } else {
                    // A record of an epoch already held carries no key to
                    // take. It has to be made with that epoch's key, which no
                    // server has, and the chain from the newest record pins
                    // it, so who signed it is not asked: a server that hid the
                    // list naming the signer would hide the removal with it.
                    let held = keys
                        .get(usize::from(epoch) - 1)
                        .ok_or_else(rejected_epoch)?;
                    if !record.confirmed_by(vault_id, held) {
                        return Err(rejected_epoch());
                    }
                }
                removed.extend(record.removed().iter().map(|fp| b64_encode(fp)));
                trust.take(record, vault_id, &session.identity.ed_pub());
                for (_, blob_id) in later.iter().filter(|(at, _)| *at == epoch) {
                    if let Some(list) = self.fetch_list(session, *blob_id).await?
                        && !removed.contains(&list.signer)
                        && !barred.contains(&list.signer)
                    {
                        let roster = open_list(vault_id, &keys, &list)?;
                        note_self_named(&mut self_named, &list, &roster);
                        add_listed(&mut listed, roster);
                    }
                }
            }
        }
        Ok(Some(Keys {
            epoch: server_epoch,
            key,
            links,
            record: newest,
            removed,
            listed,
            trust,
            retracted,
            self_named,
            newer_missing,
        }))
    }

    /// Saves `keys` as this device's and applies them to `session`, with the
    /// removals they record and those in `seen`, under the names the person
    /// saw, all in one write. A failure leaves the old ones in place and the
    /// next round follows again.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the secret store fails.
    pub(crate) async fn adopt_keys(
        &mut self,
        session: &mut VaultSession,
        keys: Keys,
        mut seen: Vec<RemovedDevice>,
    ) -> Result<(), ClientError> {
        seen.extend(keys.removed_names(session));
        // The next key ends what a Recover owes, in the same write.
        let recover = session
            .recover
            .clone()
            .filter(|choice| keys.epoch <= choice.from);
        let stored = self.seal_keys(
            session.vault_id,
            &session.identity,
            &keys,
            &session.recovery_public,
            session.recovery_from.as_deref(),
            recover.as_ref(),
        )?;
        let secrets = self.secrets();
        let removed = entry::edit(secrets, session.vault_id, &session.identity, |entry| {
            entry.keys = stored;
            entry.note_removed(seen);
            entry.removed.clone()
        })
        .await?;
        session
            .roster
            .retain(|r| !removed.iter().any(|d| d.fingerprint == r.fingerprint));
        session.recover = recover;
        session.newer_missing = keys.newer_missing;
        session.swap_keys(&keys);
        Ok(())
    }

    /// Posts the record that removes `remove` and starts the epoch after
    /// `session`'s, under `key` wrapped to `recipients`, which are the devices
    /// that stay: the server signs out every other one. `root` is the first manifest of the new
    /// history, sealed under `key` and already sent. `after` is the feed
    /// number the caller had read when it built the root. Returns the keys to
    /// adopt and the fingerprints of the devices the server signed out.
    ///
    /// # Errors
    /// [`ClientError::Rejected`] with `stale_epoch` when another record got
    /// there first, `changes_arrived` when a device that stays sent changes
    /// after `after`; transport errors.
    // Reason: the parts of one record.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn post_key_record(
        &mut self,
        session: &VaultSession,
        key: VaultKey,
        root: HistoryRoot,
        recipients: &[Recipient],
        remove: &[[u8; 16]],
        after: u64,
    ) -> Result<(Keys, Vec<String>), ClientError> {
        let epoch = session
            .epoch
            .checked_add(1)
            .ok_or(ClientError::WrongState("out of key epochs"))?;
        // The record this device's key came from: none at the first key.
        let previous = record_hash(session.record.as_deref())?;
        let record = seal_key_record(
            self.rng(),
            session.vault_id,
            &session.identity.signing,
            &session.vault_key,
            &key,
            epoch,
            previous,
            &session.recovery_public,
            root,
            recipients,
            remove,
        )?;
        let remove: Vec<String> = remove.iter().map(|fp| b64_encode(fp)).collect();
        let keep: Vec<String> = recipients
            .iter()
            .map(|r| b64_encode(&r.fingerprint))
            .collect();
        let body = serde_json::json!({
            "epoch": epoch,
            "remove": remove,
            "record": b64_encode(&record),
            "keep": keep,
            "after": after,
            "root": root.blob_id.to_string(),
        })
        .to_string()
        .into_bytes();
        let path = format!("/v1/vaults/{}/epochs", session.vault_id);
        let reply = self
            .call_for_engine(
                HttpMethod::Post,
                &path,
                &body,
                Some(&session.identity),
                false,
            )
            .await?;
        // The removal is made: a reply that cannot be read must not lose the key.
        let signed_out = serde_json::from_slice::<serde_json::Value>(&reply.body)
            .ok()
            .and_then(|reply| serde_json::from_value(reply["removed"].clone()).ok())
            .unwrap_or_default();
        let parsed = KeyRecord::parse(&record)?;
        let mut links = session.links.clone();
        links.push(parsed.link().clone());
        let mut trust = session.trust.clone();
        trust.take(&parsed, session.vault_id, &session.identity.ed_pub());
        let keys = Keys {
            epoch,
            key,
            links,
            record: Some(sha256_hex(&record)),
            removed: remove,
            listed: Vec::new(),
            trust,
            retracted: Vec::new(),
            self_named: Vec::new(),
            newer_missing: false,
        };
        Ok((keys, signed_out))
    }

    /// The server's copy of the recovery public key, as the device that made
    /// the vault sent it.
    pub(crate) async fn server_recovery_public(
        &mut self,
        vault_id: VaultId,
    ) -> Result<Option<[u8; 32]>, ClientError> {
        let path = format!("/v1/vaults/{vault_id}/slot");
        let reply = self
            .call_json(HttpMethod::Get, &path, b"", None, false)
            .await?;
        Ok(reply["recovery_pub"]
            .as_str()
            .and_then(|text| b64_decode(text).ok())
            .and_then(|bytes| <[u8; 32]>::try_from(bytes.as_slice()).ok()))
    }

    /// The server's key records, oldest first, each with its hash. With
    /// `up_to_bad`, those before the first that cannot be read, and whether
    /// there is one.
    async fn key_records(
        &mut self,
        session: &VaultSession,
        up_to_bad: bool,
    ) -> Result<(Vec<(KeyRecord, String)>, bool), ClientError> {
        let mut out: Vec<(KeyRecord, String)> = Vec::new();
        let mut read = 0;
        loop {
            // The newest epoch read; 0 to begin with.
            let since = if out.is_empty() { 0 } else { out.len() + 1 };
            let path = format!("/v1/vaults/{}/epochs?since={since}", session.vault_id);
            let reply = self
                .get_json(&path, session)
                .await
                .map_err(|error| match error {
                    // The answer to a route the server does not have. A vault
                    // it does not have answers `vault_not_found`.
                    ClientError::Rejected { code, .. } if code == "not_found" => {
                        ClientError::OldServer
                    }
                    other => other,
                })?;
            let rows = reply["records"]
                .as_array()
                .ok_or(ClientError::BadResponse)?;
            for row in rows {
                if let Err(error) = take_record(&mut out, &mut read, row) {
                    return if up_to_bad {
                        Ok((out, true))
                    } else {
                        Err(error)
                    };
                }
            }
            if reply["has_more"].as_bool() != Some(true) {
                return Ok((out, false));
            }
            if rows.is_empty() {
                return if up_to_bad {
                    Ok((out, true))
                } else {
                    Err(ClientError::BadResponse)
                };
            }
        }
    }

    /// The ids of the device lists after feed number `since`: every snapshot
    /// manifest.
    /// The device lists in the feed after `since`, in order. With
    /// `newest_only`, the newest each device sent under each key, which names
    /// whoever its older ones did: a device can send lists without end, and a
    /// recovery key has to get through them.
    async fn list_ids(
        &mut self,
        session: &VaultSession,
        since: &str,
        newest_only: bool,
    ) -> Result<Vec<BlobId>, ClientError> {
        let vault_id = session.vault_id;
        let mut cursor = since.to_owned();
        // Kept by (who sent it, how many histories began before it), or by its
        // place in the feed when all are wanted or the server names no sender.
        let mut ids = BTreeMap::new();
        let mut newest: BTreeMap<(String, usize), usize> = BTreeMap::new();
        let (mut place, mut histories) = (0_usize, 0_usize);
        loop {
            let path = format!("/v1/vaults/{vault_id}/changes?since={cursor}&limit=500");
            let page = self.get_json(&path, session).await?;
            let rows = page["changes"].as_array().ok_or(ClientError::BadResponse)?;
            for row in rows {
                // A root is a snapshot too, and names the devices that stay.
                let kind = row["kind"].as_u64();
                if ![Kind::SnapshotManifest, Kind::RootManifest]
                    .iter()
                    .any(|list| kind == Some(u64::from(list.byte())))
                {
                    continue;
                }
                let blob_id: BlobId = row["blob_id"]
                    .as_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or(ClientError::BadResponse)?;
                // A removal's root starts the history of the next key.
                if kind == Some(u64::from(Kind::RootManifest.byte())) {
                    histories += 1;
                }
                place += 1;
                ids.insert(place, blob_id);
                if newest_only
                    && let Some(sender) = row["sender"].as_str()
                    && let Some(older) = newest.insert((sender.to_owned(), histories), place)
                {
                    ids.remove(&older);
                }
            }
            let next = page["next_cursor"]
                .as_str()
                .ok_or(ClientError::BadResponse)?;
            if page["has_more"].as_bool() != Some(true) {
                return Ok(ids.into_values().collect());
            }
            if next == cursor || rows.is_empty() {
                return Err(ClientError::BadResponse);
            }
            next.clone_into(&mut cursor);
        }
    }

    /// One device list, its signature checked. `None` for one that cannot be
    /// taken: from a newer version, under no signature that holds, or gone from
    /// the server. It names nobody here, and whoever reads the history says so.
    async fn fetch_list(
        &mut self,
        session: &VaultSession,
        blob_id: BlobId,
    ) -> Result<Option<SealedList>, ClientError> {
        let vault_id = session.vault_id;
        let path = format!("/v1/vaults/{vault_id}/blobs/{blob_id}");
        let response = self
            .call_for_engine(HttpMethod::Get, &path, b"", Some(&session.identity), false)
            .await;
        let mut bytes = match response {
            Ok(response) => response.body,
            Err(ClientError::Rejected {
                status: 404, code, ..
            }) if code == "not_found" => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let Ok(change) = verify_change(&bytes, vault_id, blob_id) else {
            return Ok(None);
        };
        let Ok(header) = parse_header(change.envelope) else {
            return Ok(None);
        };
        let (epoch, signer, length) = (
            header.epoch,
            device_fingerprint_text(&change.signer),
            change.envelope.len(),
        );
        bytes.truncate(length);
        Ok(Some(SealedList {
            blob_id,
            epoch,
            signer,
            sealed: bytes,
        }))
    }

    async fn get_json(
        &mut self,
        path: &str,
        session: &VaultSession,
    ) -> Result<serde_json::Value, ClientError> {
        let response = self
            .call_for_engine(HttpMethod::Get, path, b"", Some(&session.identity), false)
            .await?;
        serde_json::from_slice(&response.body).map_err(|_| ClientError::BadResponse)
    }
}

/// An entry's signing key and the fingerprint that key has. The fingerprint
/// written in the entry is a label anyone writing a list could set.
fn signer_of(entry: &RosterEntry) -> Option<(String, [u8; 32])> {
    let ed = <[u8; 32]>::try_from(b64_decode(&entry.ed_pub).ok()?.as_slice()).ok()?;
    Some((device_fingerprint_text(&ed), ed))
}

/// Whether the device named by `entry` signed for the wrap key it names.
pub(crate) fn signed_its_wrap_key(entry: &RosterEntry) -> bool {
    let bytes = |text: &str| b64_decode(text).ok();
    let (Some(ed), Some(x), Some(signature)) = (
        bytes(&entry.ed_pub).and_then(|b| <[u8; 32]>::try_from(b).ok()),
        bytes(&entry.x25519_pub).and_then(|b| <[u8; 32]>::try_from(b).ok()),
        bytes(&entry.wrap_sig).and_then(|b| <[u8; 64]>::try_from(b).ok()),
    ) else {
        return false;
    };
    delu_crypt::verify_wrap_key(&ed, &x, &signature).is_ok()
}

fn record_at(records: &[(KeyRecord, String)], epoch: u16) -> Option<&(KeyRecord, String)> {
    records.get(usize::from(epoch.checked_sub(2)?))
}

/// Opens a list with the key of its epoch; `keys[i]` is epoch `i + 1`.
fn open_list(
    vault_id: delu_crypt::VaultId,
    keys: &[VaultKey],
    list: &SealedList,
) -> Result<Vec<RosterEntry>, ClientError> {
    let key = list
        .epoch
        .checked_sub(1)
        .and_then(|i| keys.get(usize::from(i)))
        .ok_or_else(rejected_epoch)?;
    let kind = if parse_header(&list.sealed)?.kind_byte == Kind::RootManifest.byte() {
        Kind::RootManifest
    } else {
        Kind::SnapshotManifest
    };
    // One that does not open, or does not read, names nobody: what a device
    // writes there must not stop its own removal. The round that reads the
    // history says so.
    let opened = delu_crypt::open(key.as_bytes(), kind, vault_id, list.blob_id, &list.sealed);
    Ok(opened
        .ok()
        .and_then(|opened| SnapshotManifest::decode(&opened.plaintext).ok())
        .map_or_else(Vec::new, |snapshot| snapshot.roster))
}

/// The fingerprint text of a roster entry's device, from its own key: the
/// text in the entry is a label anyone writing a list could set.
pub(crate) fn entry_fingerprint(entry: &RosterEntry) -> Option<([u8; 16], Recipient)> {
    let ed = <[u8; 32]>::try_from(b64_decode(&entry.ed_pub).ok()?.as_slice()).ok()?;
    let x = <[u8; 32]>::try_from(b64_decode(&entry.x25519_pub).ok()?.as_slice()).ok()?;
    let fingerprint = delu_crypt::device_fingerprint(&ed);
    (entry.fingerprint == device_fingerprint_text(&ed)).then_some((
        fingerprint,
        Recipient {
            fingerprint,
            x25519_public: x,
        },
    ))
}
