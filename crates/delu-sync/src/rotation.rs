//! Key epochs (§7.2 "Removing a device"): following the server's key records
//! and making one. Rounds, recovery, approving a device and Merge and sync all
//! reach the newest key through [`Client::follow_keys`].
//!
//! A record is believed only if it opens: it is signed by a device named in a
//! list sealed under a key already held, and it carries the previous key
//! sealed under the new one. Nothing is saved until the whole chain has opened.

use delu_crypt::{
    BlobId, KeyChainLink, KeyRecord, Kind, Reader, Recipient, VaultId, VaultKey, b64_encode,
    device_fingerprint_text, open_key_chain_link, parse_header, seal_key_record, sha256_hex,
};
use delu_ports::{HttpMethod, RandomSource};
use x25519_dalek::StaticSecret;

use crate::client::{Client, ClientError, RemovedDevice, VaultSession, b64_decode};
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
}

/// A device list as stored: a sealed snapshot manifest and its id.
struct SealedList {
    blob_id: BlobId,
    epoch: u16,
    sealed: Vec<u8>,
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
    // Reason: the checks on a record read best in the order they run.
    #[allow(clippy::too_many_lines)]
    pub(crate) async fn follow_keys(
        &mut self,
        session: &VaultSession,
        follow: Follow<'_>,
    ) -> Result<Keys, ClientError> {
        let vault_id = session.vault_id;
        let records = self.key_records(session).await?;
        let server_epoch =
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

        let newest = record_at(&records, server_epoch).map(|(_, hash)| hash.clone());
        // Nothing to take: the records are not read for anything else.
        if !follow.rewind
            && server_epoch == session.epoch
            && links == session.links
            && newest == session.record
        {
            return Ok(Keys {
                epoch: server_epoch,
                key,
                links,
                record: newest,
                removed: Vec::new(),
                listed: Vec::new(),
            });
        }

        let mut listed = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        // A removed device never hands out a key again, even when a server
        // that went back has lost the record that says so.
        let barred: Vec<String> = self
            .removed_devices(vault_id)
            .await?
            .into_iter()
            .map(|device| device.fingerprint)
            .collect();
        if server_epoch > 1 {
            let lists = self.sealed_lists(session, follow.since).await?;
            if lists.iter().any(|list| list.epoch > server_epoch) {
                return Err(rejected_epoch());
            }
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
            for list in lists.iter().filter(|list| list.epoch <= common) {
                listed.extend(open_list(vault_id, &keys, list)?);
            }
            for epoch in 2..=server_epoch {
                let (record, _) = record_at(&records, epoch).ok_or(ClientError::BadResponse)?;
                // The lists a server that went back shows now can name anyone,
                // so carrying on from it takes a key only from a device this
                // one knew before.
                let shown = (!follow.rewind || epoch <= common).then_some(&listed);
                let trusted: Vec<[u8; 32]> = follow
                    .known
                    .iter()
                    .chain(&session.roster)
                    .chain(shown.into_iter().flatten())
                    .filter_map(signer_of)
                    .filter(|(fingerprint, _)| !removed.contains(fingerprint))
                    .filter(|(fingerprint, _)| epoch <= common || !barred.contains(fingerprint))
                    .map(|(_, ed)| ed)
                    // Recovering, this device is new: it has signed nothing,
                    // so its own entry vouches for no record.
                    .filter(|ed| follow.recovery.is_none() || *ed != session.identity.ed_pub())
                    .collect();
                if epoch > common {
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
                        Err(error) => return Err(error.into()),
                    };
                    links.push(record.link().clone());
                    keys.push(key.clone());
                    for list in lists.iter().filter(|list| list.epoch == epoch) {
                        listed.extend(open_list(vault_id, &keys, list)?);
                    }
                } else if !record.signed_by(vault_id, &trusted) {
                    // A record of an epoch already held carries no key to
                    // check it by. Unsigned, it removes nobody.
                    continue;
                }
                removed.extend(record.removed().iter().map(|fp| b64_encode(fp)));
            }
        }
        Ok(Keys {
            epoch: server_epoch,
            key,
            links,
            record: newest,
            removed,
            listed,
        })
    }

    /// Saves `keys` as this device's and applies them to `session`. The keys
    /// are written last and in one entry, so a failure leaves the old ones in
    /// place and the next round follows again.
    ///
    /// # Errors
    /// [`ClientError::Transport`] when the secret store fails.
    pub(crate) async fn adopt_keys(
        &mut self,
        session: &mut VaultSession,
        keys: Keys,
    ) -> Result<(), ClientError> {
        let names: Vec<RemovedDevice> = keys
            .removed
            .iter()
            .map(|fingerprint| RemovedDevice {
                fingerprint: fingerprint.clone(),
                name: keys
                    .listed
                    .iter()
                    .chain(&session.roster)
                    .rev()
                    .find(|r| r.fingerprint == *fingerprint)
                    .map_or_else(String::new, |r| r.name.clone()),
            })
            .collect();
        self.note_removed(session, names).await?;
        self.save_keys(
            session.vault_id,
            &session.identity,
            keys.epoch,
            &keys.key,
            &session.recovery_public,
            session.recovery_from.as_deref(),
            &keys.links,
            keys.record.as_deref(),
        )
        .await?;
        session.epoch = keys.epoch;
        session.vault_key = keys.key;
        session.links = keys.links;
        session.record = keys.record;
        Ok(())
    }

    /// Posts the record that removes `remove` and starts the epoch after
    /// `session`'s, under a new key wrapped to `recipients`. Returns the keys
    /// to adopt.
    ///
    /// # Errors
    /// [`ClientError::Rejected`] with `stale_epoch` when another record got
    /// there first; transport errors.
    pub(crate) async fn post_key_record(
        &mut self,
        session: &VaultSession,
        recipients: &[Recipient],
        remove: &[[u8; 16]],
    ) -> Result<Keys, ClientError> {
        let epoch = session
            .epoch
            .checked_add(1)
            .ok_or(ClientError::WrongState("out of key epochs"))?;
        let key = self.new_vault_key()?;
        let record = seal_key_record(
            self.rng(),
            session.vault_id,
            &session.identity.signing,
            &session.vault_key,
            &key,
            epoch,
            &session.recovery_public,
            recipients,
            remove,
        )?;
        let remove: Vec<String> = remove.iter().map(|fp| b64_encode(fp)).collect();
        let body = serde_json::json!({
            "epoch": epoch,
            "remove": remove,
            "record": b64_encode(&record),
        })
        .to_string()
        .into_bytes();
        let path = format!("/v1/vaults/{}/epochs", session.vault_id);
        self.call_for_engine(
            HttpMethod::Post,
            &path,
            &body,
            Some(&session.identity),
            false,
        )
        .await?;
        let mut links = session.links.clone();
        links.push(KeyRecord::parse(&record)?.link().clone());
        Ok(Keys {
            epoch,
            key,
            links,
            record: Some(sha256_hex(&record)),
            removed: remove,
            listed: Vec::new(),
        })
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

    /// The server's key records, oldest first, each with its hash.
    async fn key_records(
        &mut self,
        session: &VaultSession,
    ) -> Result<Vec<(KeyRecord, String)>, ClientError> {
        let path = format!("/v1/vaults/{}/epochs?since=0", session.vault_id);
        let reply = self
            .get_json(&path, session)
            .await
            .map_err(|error| match error {
                // The answer to a route the server does not have. A vault
                // it does not have answers `vault_not_found`.
                ClientError::Rejected { code, .. } if code == "not_found" => ClientError::OldServer,
                other => other,
            })?;
        let rows = reply["records"]
            .as_array()
            .ok_or(ClientError::BadResponse)?;
        let mut out = Vec::with_capacity(rows.len());
        for (epoch, row) in (2u16..).zip(rows) {
            let text = row["record"].as_str().ok_or(ClientError::BadResponse)?;
            let bytes = b64_decode(text)?;
            let record = KeyRecord::parse(&bytes)?;
            if record.epoch() != epoch || row["epoch"].as_u64() != Some(u64::from(epoch)) {
                return Err(ClientError::BadResponse);
            }
            out.push((record, sha256_hex(&bytes)));
        }
        Ok(out)
    }

    /// The device lists after feed number `since`: every snapshot manifest.
    async fn sealed_lists(
        &mut self,
        session: &VaultSession,
        since: &str,
    ) -> Result<Vec<SealedList>, ClientError> {
        let vault_id = session.vault_id;
        let mut cursor = since.to_owned();
        let mut lists = Vec::new();
        loop {
            let path = format!("/v1/vaults/{vault_id}/changes?since={cursor}&limit=500");
            let page = self.get_json(&path, session).await?;
            let rows = page["changes"].as_array().ok_or(ClientError::BadResponse)?;
            for row in rows {
                if row["kind"].as_u64() != Some(u64::from(Kind::SnapshotManifest.byte())) {
                    continue;
                }
                let blob_id: BlobId = row["blob_id"]
                    .as_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or(ClientError::BadResponse)?;
                let path = format!("/v1/vaults/{vault_id}/blobs/{blob_id}");
                let sealed = self
                    .call_for_engine(HttpMethod::Get, &path, b"", Some(&session.identity), false)
                    .await?
                    .body;
                let Ok(header) = parse_header(&sealed) else {
                    continue;
                };
                lists.push(SealedList {
                    blob_id,
                    epoch: header.epoch,
                    sealed,
                });
            }
            let next = page["next_cursor"]
                .as_str()
                .ok_or(ClientError::BadResponse)?;
            if page["has_more"].as_bool() != Some(true) {
                return Ok(lists);
            }
            if next == cursor || rows.is_empty() {
                return Err(ClientError::BadResponse);
            }
            next.clone_into(&mut cursor);
        }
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
    let opened = delu_crypt::open(
        key.as_bytes(),
        Kind::SnapshotManifest,
        vault_id,
        list.blob_id,
        &list.sealed,
    )?;
    // A list from a newer version names nobody here; the round that reads it
    // stops and says so.
    Ok(SnapshotManifest::decode(&opened.plaintext)
        .map_or_else(|_| Vec::new(), |snapshot| snapshot.roster))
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
