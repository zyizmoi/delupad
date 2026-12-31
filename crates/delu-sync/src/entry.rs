//! The one secret-store entry a synced library has, `delu-sync/<vault>/device`
//! (§7.2): everything this device needs for it, so that a Mac asks about one
//! entry and no more.
//!
//! A change is a read, an edit and a write, under one lock, so that two writers
//! cannot undo each other. A read that fails or does not parse never leads to a
//! write. Only [`create`] makes the entry: set-up, joining and Restore.

use delu_crypt::VaultId;
use delu_ports::{SecretStore, SecretValue};
use futures::lock::Mutex;
use zeroize::Zeroize as _;

use crate::client::{ClientError, DeviceIdentity, RemovedDevice, StoredKeys};
use crate::manifest::RosterEntry;

/// Held from the read to the write of every change to any entry.
static CHANGING: Mutex<()> = Mutex::new(());

const VERSION: u8 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct DeviceEntry {
    v: u8,
    /// Both device seeds.
    identity: String,
    pub(crate) keys: StoredKeys,
    /// The device list this device verified; `None` until one is saved.
    pub(crate) roster: Option<Vec<RosterEntry>>,
    /// The devices this one knows were removed: a server restored from an older
    /// backup lets them in again.
    pub(crate) removed: Vec<RemovedDevice>,
    /// The rollback anchor (§7.4).
    pub(crate) head: Option<String>,
    /// The copy is made ready and not turned on: there is no session yet.
    pub(crate) pending: bool,
}

impl Drop for DeviceEntry {
    fn drop(&mut self) {
        self.identity.zeroize();
    }
}

impl DeviceEntry {
    pub(crate) fn new(identity: &DeviceIdentity, keys: StoredKeys) -> Self {
        Self {
            v: VERSION,
            identity: identity.to_stored(),
            keys,
            roster: None,
            removed: Vec::new(),
            head: None,
            pending: false,
        }
    }

    pub(crate) fn identity(&self) -> Result<DeviceIdentity, ClientError> {
        DeviceIdentity::from_stored(&self.identity)
    }

    /// Records removals and drops those devices from the list, so that no later
    /// key is wrapped to them.
    pub(crate) fn note_removed(&mut self, gone: Vec<RemovedDevice>) {
        for device in gone {
            match self
                .removed
                .iter_mut()
                .find(|d| d.fingerprint == device.fingerprint)
            {
                // A device removed a second time has left the list: keep its name.
                Some(old) if old.name.is_empty() => old.name = device.name,
                Some(_) => {}
                None => self.removed.push(device),
            }
        }
        if let Some(roster) = &mut self.roster {
            roster.retain(|r| !self.removed.iter().any(|d| d.fingerprint == r.fingerprint));
        }
    }
}

/// The name of `part` of what is kept for `vault_id`.
pub(crate) fn name(vault_id: VaultId, part: &str) -> String {
    format!("delu-sync/{vault_id}/{part}")
}

/// The entry of `vault_id`, if this device has one.
///
/// # Errors
/// [`ClientError::Transport`] when the store does not answer, and
/// [`ClientError::BadResponse`] for an entry that does not read.
pub(crate) async fn read(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
) -> Result<Option<DeviceEntry>, ClientError> {
    let Some(stored) = secrets.get(&name(vault_id, "device")).await? else {
        return Ok(None);
    };
    let entry: DeviceEntry =
        serde_json::from_str(stored.expose()).map_err(|_| ClientError::BadResponse)?;
    if entry.v != VERSION {
        return Err(ClientError::BadResponse);
    }
    Ok(Some(entry))
}

async fn write(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
    entry: &DeviceEntry,
) -> Result<(), ClientError> {
    let text = serde_json::to_string(entry).map_err(|_| ClientError::BadResponse)?;
    let value = SecretValue::new(text);
    Ok(secrets.set(&name(vault_id, "device"), value).await?)
}

/// Makes the entry, or puts a new one in the place of the old one, which `make`
/// is given. Only set-up, joining and Restore call this.
///
/// # Errors
/// As [`read`], with nothing written; [`ClientError::Transport`] when the
/// store does not take it.
pub(crate) async fn create(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
    make: impl FnOnce(Option<DeviceEntry>) -> DeviceEntry + Send,
) -> Result<(), ClientError> {
    let _changing = CHANGING.lock().await;
    let old = read(secrets, vault_id).await?;
    write(secrets, vault_id, &make(old)).await
}

/// Changes the entry that `own` belongs to, in one write. A late writer makes
/// none: a forgotten device stays forgotten, and a device that joined again
/// does not get the keys of its old identity.
///
/// # Errors
/// As [`create`]; [`ClientError::WrongState`], with nothing written, when
/// there is no entry of `own`.
pub(crate) async fn edit<T: Send>(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
    own: &DeviceIdentity,
    change: impl FnOnce(&mut DeviceEntry) -> T + Send,
) -> Result<T, ClientError> {
    const GONE: &str = "this device no longer holds the library's keys";
    let _changing = CHANGING.lock().await;
    let Some(mut entry) = read(secrets, vault_id).await? else {
        return Err(ClientError::WrongState(GONE));
    };
    if entry.identity()?.ed_pub() != own.ed_pub() {
        return Err(ClientError::WrongState(GONE));
    }
    let out = change(&mut entry);
    write(secrets, vault_id, &entry).await?;
    Ok(out)
}

/// Deletes the entry. It waits for a change under way, which would write it
/// again.
///
/// # Errors
/// [`ClientError::Transport`] on storage failure.
pub(crate) async fn delete(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
) -> Result<(), ClientError> {
    let _changing = CHANGING.lock().await;
    Ok(secrets.delete(&name(vault_id, "device")).await?)
}

#[cfg(test)]
mod tests {
    use std::task::Poll;

    use delu_ports::{MemorySecretStore, PortError, PortFuture};

    use super::*;

    /// A store that lets another writer run between a read and its answer.
    struct Slow(MemorySecretStore);

    async fn yield_once() {
        let mut yielded = false;
        std::future::poll_fn(|cx| {
            if std::mem::replace(&mut yielded, true) {
                Poll::Ready(())
            } else {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        })
        .await;
    }

    impl SecretStore for Slow {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
            Box::pin(async move {
                let found = self.0.get(key).await;
                yield_once().await;
                found
            })
        }
        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> PortFuture<'a, Result<(), PortError>> {
            self.0.set(key, value)
        }
        fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
            self.0.delete(key)
        }
    }

    fn device(seed: char) -> DeviceIdentity {
        let seed = seed.to_string().repeat(42) + "A";
        DeviceIdentity::from_stored(&format!("{seed}.{seed}")).expect("an identity")
    }

    /// A device that joined again has a new identity: a late writer of the old one changes
    /// nothing.
    #[test]
    fn a_late_write_of_an_old_identity_changes_nothing() {
        let secrets = MemorySecretStore::new();
        let vault_id: VaultId = "6QKMD3M72YN42T1KZWNSEVERH8".parse().expect("an id");
        let (old, new) = (device('A'), device('B'));
        futures::executor::block_on(async {
            create(&secrets, vault_id, |_| {
                DeviceEntry::new(&new, StoredKeys::default())
            })
            .await
            .expect("made");
            let late = edit(&secrets, vault_id, &old, |e| e.pending = true).await;
            assert!(matches!(late, Err(ClientError::WrongState(_))));
            let kept = read(&secrets, vault_id)
                .await
                .expect("reads")
                .expect("is there");
            assert!(!kept.pending);
            assert_eq!(kept.identity().expect("reads").ed_pub(), new.ed_pub());
        });
    }

    #[test]
    fn an_entry_that_does_not_read_is_not_replaced() {
        let secrets = MemorySecretStore::new();
        let vault_id: VaultId = "6QKMD3M72YN42T1KZWNSEVERH8".parse().expect("an id");
        let key = name(vault_id, "device");
        futures::executor::block_on(async {
            secrets
                .set(&key, SecretValue::new("cut off"))
                .await
                .expect("stored");
            let made = create(&secrets, vault_id, |_| {
                DeviceEntry::new(&device('A'), StoredKeys::default())
            })
            .await;
            assert!(made.is_err());
            let kept = secrets.get(&key).await.expect("reads").expect("is there");
            assert_eq!(kept.expose(), "cut off");
        });
    }

    #[test]
    fn two_writes_at_once_keep_both() {
        let secrets = Slow(MemorySecretStore::new());
        let vault_id: VaultId = "6QKMD3M72YN42T1KZWNSEVERH8".parse().expect("an id");
        let seed = "A".repeat(43);
        let own = DeviceIdentity::from_stored(&format!("{seed}.{seed}")).expect("an identity");
        let gone = |fingerprint: &str| {
            vec![RemovedDevice {
                fingerprint: fingerprint.to_owned(),
                name: String::new(),
            }]
        };
        futures::executor::block_on(async {
            create(&secrets, vault_id, |_| {
                DeviceEntry::new(&own, StoredKeys::default())
            })
            .await
            .expect("made");
            let (a, b) = futures::future::join(
                edit(&secrets, vault_id, &own, |e| e.note_removed(gone("one"))),
                edit(&secrets, vault_id, &own, |e| e.note_removed(gone("two"))),
            )
            .await;
            a.and(b).expect("both written");
            let entry = read(&secrets, vault_id).await.expect("reads");
            assert_eq!(entry.expect("an entry").removed.len(), 2);
        });
    }
}
