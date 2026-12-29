//! Delu Sync client ceremonies (§7.2, §7.6): create a vault, recover into
//! one with nothing enrolled, pair a new device by QR or by manual PAKE
//! code, and publish the roster snapshot that enrols the new device.
//!
//! Pure logic over ports: HTTP goes through [`HttpClient`], device keys and
//! the self-wrapped vault key through [`SecretStore`], time through
//! [`Clock`], randomness through [`RandomSource`]. No GPUI, no filesystem,
//! no sockets of its own — the app supplies adapters and screens later
//! (after owner mockups); tests drive the whole flow against the slice-2
//! in-memory server behind a fake `HttpClient`.
//!
//! Storage in `SecretStore` (all values base64url, namespaced by vault):
//! `delu-sync/<vault>/identity` (both device seeds joined with `.` — on the
//! web the slice-6 `WebCrypto` adapter replaces this layer) and
//! `…/vault-key`: one record holding every key the device has for the vault:
//! the current vault key self-wrapped to the device X25519 key (versioned
//! ECIES, `"delu-sync-vault-wrap-v1"`, zeroized after unwrap), the links
//! that open the older ones and the recovery public key.
//! The recovery key is not stored: [`Client::prepare_vault`] returns it once for the person
//! to keep. Only while the copy waits to be turned on can it be kept here
//! ([`Client::keep_prepared`]).

use std::collections::BTreeMap;

use delu_crypt::{
    ApproverHello, BlobId, HistoryRoot, JoinPayload, KeyChainLink, Kind, ManualPake, PairContext,
    PairingId, RecoveryKey, RecoveryWrappingKey, SealedSlot, Spake2Pake, Spake2Responder, VaultId,
    VaultKey, WrapPayload, b64_decode as crypt_b64_decode, b64_encode, canonical_request,
    device_fingerprint, device_fingerprint_text, enrol_signing_key, generate_pairing_secret,
    generate_signing_key, generate_wrap_secret, nonce_text, normalize_manual_code, open_join,
    open_slot, open_vault_key_at_epoch, open_wrap, open_wrap_manual, pair_key,
    recovery_wrap_secret, seal_join, seal_wrap, seal_wrap_manual, sign_change, sign_recover,
    sign_recovery_cancel, sign_recovery_delete, sign_request, signing_public_bytes,
    unwrap_vault_key_self, wrap_public_bytes, wrap_vault_key_self,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, RandomSource, SecretStore,
    SecretValue,
};
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::graph::{HistoryStart, KeyTrust};
use crate::manifest::{ManifestError, SnapshotManifest};
use crate::qr::{PairingInvite, QrError};
use crate::rotation::{Follow, Keys, entry_fingerprint, signed_its_wrap_key};

/// Why a ceremony failed. Server error codes pass through in `Rejected` so
/// the UI can show the server's sentence for the codes it knows.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientError {
    /// The server is from before this app: its version is older than this app
    /// needs (§7.5), or it has no key epochs.
    #[error(
        "Your sync server is older than this app. Update the server to keep syncing. Your notes are unchanged."
    )]
    OldServer,
    /// Carrying on from a server that went back, the newer key is signed by a
    /// device only that server's lists name: one added since, or a removed one
    /// under a new name. Nothing is taken either way.
    #[error("the new key comes from a device this one has never seen")]
    UnfamiliarSigner,
    /// While the key change a Recover owes waited, a new key arrived that no
    /// kept device signed: the recovery key was used on another device, or
    /// somebody else made it. It is not taken.
    #[error("Your recovery key was used on another device. Use it here to sync again.")]
    RecoveredElsewhere,
    /// The HTTP or secret-store transport failed.
    #[error(transparent)]
    Transport(#[from] PortError),
    /// A `delu-crypt` operation failed (decryption, signature, slot…).
    #[error(transparent)]
    Crypto(#[from] delu_crypt::Error),
    /// A QR payload would not decode.
    #[error(transparent)]
    Qr(#[from] QrError),
    /// A manifest would not decode.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// The server refused the request with a protocol error code.
    #[error("server refused ({code})")]
    Rejected {
        /// HTTP status.
        status: u16,
        /// Machine code from the server's error body.
        code: String,
        /// `Retry-After` seconds when the server sent one (429s).
        retry_after_secs: Option<u64>,
    },
    /// The library on the server is being deleted (410 `vault_deleting`).
    #[error("the synced copy is being deleted")]
    Deleting(Deleting),
    /// The server answered outside the protocol (bad JSON, wrong shape).
    #[error("unexpected server response")]
    BadResponse,
    /// A web page answered, not a sync server: the server was deleted, or
    /// something in between, such as a hotel's sign-in page, took the request.
    #[error("no sync server answered at this address")]
    NoServer,
    /// The other side has not answered yet; poll again later.
    #[error("pairing is still waiting")]
    Pending,
    /// One side ended the invite. Only its two sides are told.
    #[error("the invite was ended")]
    Ended(InviteEnd),
    /// No round has ended on this device yet, so it has no head to sign into
    /// the wrap of a device it adds.
    #[error("no round has ended on this device yet")]
    NotSyncedYet,
    /// The session is not in the state this step needs.
    #[error("unexpected session state: {0}")]
    WrongState(&'static str),
    /// A request the recovery key signed reached the server, or may have, and
    /// this did not finish: it may have taken effect. The same request again
    /// is safe, and finishes it.
    #[error("sent, and not finished: {0}")]
    Unfinished(Box<ClientError>),
    /// The server holds an older key than this device, or another one for
    /// the same epoch: it went back (§7.6).
    #[error("the server's keys are older than this device's")]
    Rollback,
}

/// How long a deleted library stays on the server (§7.2).
const DELETE_GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// What the server answers the recovery key about the devices.
struct DevicesForKey {
    rows: Vec<serde_json::Value>,
    deleting: Option<Deleting>,
    now_ms: Option<i64>,
}

/// The devices a Recover leaves out: every one a row or a list names that is
/// not kept and is not the new identity, rows first, as many as one removal
/// names.
fn left_out_of(
    rows: &[serde_json::Value],
    listed: &[crate::manifest::RosterEntry],
    kept: &[String],
    identity: &DeviceIdentity,
) -> Result<Vec<String>, ClientError> {
    let own = device_fingerprint_text(&identity.ed_pub());
    let rows = rows
        .iter()
        .map(|row| {
            row["fingerprint"]
                .as_str()
                .map(str::to_owned)
                .ok_or(ClientError::BadResponse)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let listed = listed
        .iter()
        .filter_map(entry_fingerprint)
        .map(|(fingerprint, _)| b64_encode(&fingerprint));
    let mut out: Vec<String> = Vec::new();
    for device in rows.into_iter().chain(listed) {
        if out.len() == MAX_REMOVED_AT_ONCE {
            break;
        }
        // The server takes nothing but a fingerprint.
        if device != own
            && !kept.contains(&device)
            && !out.contains(&device)
            && decode_array::<16>(&device).is_ok()
        {
            out.push(device);
        }
    }
    Ok(out)
}

/// Whether the server turned a request down, so that it changed nothing.
fn refused(error: &ClientError) -> bool {
    matches!(error, ClientError::Deleting(_))
        || matches!(error, ClientError::Rejected { status, .. } if *status < 500)
}

fn unfinished(error: ClientError) -> ClientError {
    match error {
        ClientError::Unfinished(_) => error,
        error => ClientError::Unfinished(Box::new(error)),
    }
}

/// The oldest server this app syncs with (`sync-protocol.md` §7.5). Raise it
/// only with a change an older server cannot serve.
const MIN_SERVER_VERSION: u32 = 1;

/// Whether a success that names no version may come from a sync server at all:
/// one from before versions answers with nothing or a JSON object. Anything
/// else is a page from something in between, such as a hotel's sign-in page.
fn could_be_a_server(body: &[u8]) -> bool {
    body.is_empty()
        || serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(body).is_ok()
}

/// One device in a server's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedDevice {
    /// Fingerprint text, as the roster carries it.
    pub fingerprint: String,
    /// Display name, empty where the server knows none.
    pub name: String,
}

/// A delete running on the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deleting {
    /// When the server purges the copy, Unix milliseconds.
    pub purge_after_ms: i64,
    /// Whether the recovery key asked for it: then only the key cancels it.
    pub by_key: bool,
}

impl Deleting {
    fn read(value: &serde_json::Value) -> Option<Self> {
        Some(Self {
            purge_after_ms: value["purge_after_ms"].as_i64()?,
            by_key: value["by_key"].as_bool()?,
        })
    }
}

/// What a recovery key finds on the server, before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recoverable {
    /// The other devices the server lets in, the first added first. `None`
    /// when their lists cannot be read: then all of them go.
    pub devices: Option<Vec<RecoverableDevice>>,
    /// The delete running, which Recover cancels.
    pub deleting: Option<Deleting>,
}

/// One device a person may keep through Recover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverableDevice {
    /// Fingerprint text, to pass to [`Client::recover`].
    pub fingerprint: String,
    /// Its name, its own list's first; `None` when no list names it.
    pub name: Option<String>,
    /// When the server added it, Unix milliseconds.
    pub added_ms: i64,
    /// Its entry, signed by itself over the key the new library key would be
    /// wrapped to, to pass to [`Client::recover`] when the person keeps it.
    /// `None` when no list the recovery key opened holds one: it is then
    /// signed out even when kept, and has to be added again.
    pub entry: Option<crate::manifest::RosterEntry>,
}

impl RecoverableDevice {
    /// Whether the person can keep it.
    #[must_use]
    pub const fn can_stay(&self) -> bool {
        self.entry.is_some()
    }
}

/// What was chosen at a Recover whose key change is not made yet (§7.2). It is
/// saved in one entry with this device's keys, and the write that saves the
/// next key ends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecoverChoice {
    /// The key number at Recover.
    pub from: u16,
    /// The devices the person kept, each as it signed itself: the new key is
    /// wrapped to these and to this device, and to no other.
    pub stays: Vec<crate::manifest::RosterEntry>,
    /// The devices to name as removed. It only says who left.
    pub out: Vec<String>,
}

/// The most devices one removal names (§7.2).
const MAX_REMOVED_AT_ONCE: usize = 64;

/// Why an invite was ended. It chooses a sentence and nothing else: the
/// server could answer any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InviteEnd {
    /// The adding device could not open what was sent: the digits typed on the
    /// new device did not match.
    Digits,
    /// The person on the adding device did not add the new one.
    Refused,
    /// The new device stopped.
    Stopped,
}

/// The reason in a pairing reply that says the invite was ended.
fn invite_end(json: &serde_json::Value) -> Option<InviteEnd> {
    (json["status"].as_str() == Some("ended")).then(|| match json["reason"].as_str() {
        Some("digits") => InviteEnd::Digits,
        Some("refused") => InviteEnd::Refused,
        _ => InviteEnd::Stopped,
    })
}

/// Client configuration: where the server is and who this device is.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientConfig {
    /// Server origin (`scheme://host[:port]`), as typed by the person.
    pub server_origin: String,
    /// This device's display name (roster and conflict copies).
    pub device_name: String,
    /// Operator creation secret, sent as `X-Delu-Creation-Secret` on vault
    /// creation when the server gate needs one.
    pub creation_secret: Option<String>,
}

impl core::fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ClientConfig")
            .field("server_origin", &self.server_origin)
            .field("device_name", &self.device_name)
            .field(
                "creation_secret",
                &self.creation_secret.as_ref().map(|_| "REDACTED"),
            )
            .finish()
    }
}

/// This device's key pair for one vault. Held in memory by the caller;
/// persisted (seed bytes) only through `SecretStore` via
/// [`DeviceIdentity::load_or_create`] / [`Client::save_device`].
pub struct DeviceIdentity {
    /// Ed25519 signing key.
    pub signing: ed25519_dalek::SigningKey,
    /// X25519 wrap secret (receives vault-key wraps).
    pub x_secret: StaticSecret,
}

/// Forwards a trait-object `RandomSource` as a sized type for the generic
/// `delu-crypt` key generators.
struct Fwd<'x>(&'x mut dyn RandomSource);

impl RandomSource for Fwd<'_> {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
        self.0.fill(dest)
    }
}

impl DeviceIdentity {
    /// A fresh identity drawn from `rng`.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] if the entropy source fails.
    pub fn generate(rng: &mut dyn RandomSource) -> Result<Self, ClientError> {
        Ok(Self {
            signing: generate_signing_key(&mut Fwd(rng))?,
            x_secret: generate_wrap_secret(&mut Fwd(rng))?,
        })
    }
    /// This device's signature over its own wrap key, for device lists.
    #[must_use]
    pub fn wrap_signature(&self) -> [u8; 64] {
        delu_crypt::sign_wrap_key(&self.signing, &self.x_pub())
    }

    /// A copy of this identity from its seed bytes, for callers that must move
    /// it into a background ceremony while keeping their own handle.
    #[must_use]
    pub fn cloned(&self) -> Self {
        Self {
            signing: ed25519_dalek::SigningKey::from_bytes(&self.signing.to_bytes()),
            x_secret: StaticSecret::from(self.x_secret.to_bytes()),
        }
    }

    /// Loads this vault's identity from `secrets`, generating and storing a
    /// fresh one when none exists yet. A partial record is `BadResponse`.
    ///
    /// # Errors
    /// [`ClientError::Transport`] or [`ClientError::BadResponse`] on a
    /// partial or malformed stored record.
    pub async fn load_or_create(
        secrets: &(dyn SecretStore + Send + Sync),
        rng: &mut (dyn RandomSource + Send),
        vault_id: VaultId,
    ) -> Result<Self, ClientError> {
        Self::load_or_create_at(secrets, rng, vault_id, "identity").await
    }

    /// [`Self::load_or_create`] under the name `part`.
    async fn load_or_create_at(
        secrets: &(dyn SecretStore + Send + Sync),
        rng: &mut (dyn RandomSource + Send),
        vault_id: VaultId,
        part: &str,
    ) -> Result<Self, ClientError> {
        if let Some(stored) = secrets.get(&secret_key(vault_id, part)).await? {
            let text = stored.expose();
            let (ed_text, x_text) = text.split_once('.').ok_or(ClientError::BadResponse)?;
            return Ok(Self::from_seeds(
                &*decode32_zeroizing(ed_text)?,
                &*decode32_zeroizing(x_text)?,
            ));
        }
        let identity = Self::generate(rng)?;
        identity.save_seeds(secrets, vault_id, part).await?;
        Ok(identity)
    }

    fn from_seeds(seed: &[u8; 32], x_bytes: &[u8; 32]) -> Self {
        Self {
            signing: ed25519_dalek::SigningKey::from_bytes(seed),
            x_secret: StaticSecret::from(*x_bytes),
        }
    }

    async fn save_seeds(
        &self,
        secrets: &(dyn SecretStore + Send + Sync),
        vault_id: VaultId,
        part: &str,
    ) -> Result<(), ClientError> {
        let joined = format!(
            "{}.{}",
            b64_encode(&self.signing.to_bytes()),
            b64_encode(&self.x_secret.to_bytes())
        );
        secrets
            .set(&secret_key(vault_id, part), SecretValue::new(joined))
            .await?;
        Ok(())
    }

    /// The Ed25519 public key.
    #[must_use]
    pub fn ed_pub(&self) -> [u8; 32] {
        signing_public_bytes(&self.signing)
    }

    /// The X25519 public key.
    #[must_use]
    pub fn x_pub(&self) -> [u8; 32] {
        wrap_public_bytes(&self.x_secret)
    }

    /// This device's fingerprint bytes.
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 16] {
        device_fingerprint(&self.ed_pub())
    }
}

impl core::fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("signing", &"REDACTED")
            .field("x_secret", &"REDACTED")
            .field("ed_pub", &self.ed_pub())
            .field("x25519_pub", &self.x_pub())
            .finish()
    }
}

/// This device's own roster entry, for the writer to upsert when publishing.
#[must_use]
pub fn own_roster_entry(identity: &DeviceIdentity, name: &str) -> crate::manifest::RosterEntry {
    crate::manifest::RosterEntry {
        fingerprint: device_fingerprint_text(&identity.ed_pub()),
        ed_pub: b64_encode(&identity.ed_pub()),
        x25519_pub: b64_encode(&identity.x_pub()),
        name: name.to_string(),
        scope: "admin".into(),
        wrap_sig: b64_encode(&identity.wrap_signature()),
        extra: serde_json::Map::new(),
    }
}

/// The roster entry for a joiner an approver opened and approved from its
/// sealed join payload (§7.2 step 4) — the only source rosters are built from.
#[must_use]
pub fn approved_roster_entry(joiner: &delu_crypt::JoinPayload) -> crate::manifest::RosterEntry {
    crate::manifest::RosterEntry {
        fingerprint: device_fingerprint_text(&joiner.ed_public),
        ed_pub: b64_encode(&joiner.ed_public),
        x25519_pub: b64_encode(&joiner.x25519_public),
        name: joiner.device_name.clone(),
        scope: "admin".into(),
        wrap_sig: b64_encode(&joiner.wrap_signature),
        extra: serde_json::Map::new(),
    }
}

/// A device this one removed from the vault.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemovedDevice {
    /// Device fingerprint (base64url text, §7.5), as the server lists it.
    pub fingerprint: String,
    /// Its name when it was removed (empty when this device never saw one).
    pub name: String,
}

/// An enrolled session: identity plus the unwrapped vault key for one epoch.
pub struct VaultSession {
    /// The vault.
    pub vault_id: VaultId,
    /// Vault key epoch.
    pub epoch: u16,
    /// Head manifest the last completed ceremony pinned, if any (§7.4).
    pub head_manifest_id: Option<BlobId>,
    /// Roster entries this device has itself verified (never copied from
    /// a server device list, review I4). The writer upserts its own entry
    /// when publishing; the approver appends the joiner via
    /// [`approved_roster_entry`].
    pub roster: Vec<crate::manifest::RosterEntry>,
    /// This device's identity in the vault.
    pub identity: DeviceIdentity,
    /// The vault key (zeroized on drop via `VaultKey`).
    pub vault_key: VaultKey,
    /// The recovery public key: a removal wraps the new vault key to it.
    pub recovery_public: [u8; 32],
    /// The fingerprint of the device that handed over
    /// `recovery_public`; `None` when this device derived it from the
    /// recovery key itself. A handed-over copy is checked against the
    /// server's before a removal wraps a key to it.
    pub recovery_from: Option<String>,
    /// The previous-key links of epochs 2 to `epoch`, which open what was
    /// sealed under older keys. A device just paired has none until its
    /// first round fetches them.
    pub links: Vec<KeyChainLink>,
    /// SHA-256 hex of the key record that started `epoch`, once seen.
    pub record: Option<String>,
    /// What the key records say: who was removed and where the history starts.
    pub trust: KeyTrust,
    /// Recover stopped before the server's newest key, at a record that does
    /// not open: newer changes may be missing, so this device only reads.
    pub newer_missing: bool,
    /// The key change a Recover leaves to be made. While it is here this
    /// device only reads, and takes a next key only from a kept device.
    pub recover: Option<RecoverChoice>,
}

impl VaultSession {
    /// Takes `keys` without saving them and returns the ones held before.
    pub(crate) fn swap_keys(&mut self, keys: &Keys) -> Keys {
        Keys {
            epoch: std::mem::replace(&mut self.epoch, keys.epoch),
            key: std::mem::replace(&mut self.vault_key, keys.key.clone()),
            links: std::mem::replace(&mut self.links, keys.links.clone()),
            record: std::mem::replace(&mut self.record, keys.record.clone()),
            trust: std::mem::replace(&mut self.trust, keys.trust.clone()),
            removed: Vec::new(),
            listed: Vec::new(),
            retracted: Vec::new(),
            self_named: Vec::new(),
            newer_missing: self.newer_missing,
        }
    }

    /// The vault key of `epoch`: the current one, or an older one opened
    /// through the links.
    ///
    /// # Errors
    /// [`delu_crypt::Error::MissingChainLink`] for an epoch this device
    /// cannot reach.
    pub fn key_for(&self, epoch: u16) -> Result<VaultKey, delu_crypt::Error> {
        open_vault_key_at_epoch(
            &self.vault_key,
            self.epoch,
            &self.links,
            self.vault_id,
            epoch,
        )
    }
}

/// Removes everything this device keeps in `secrets` for `vault_id`. Only for a synced copy that
/// went with its server: what is deleted here cannot be made again. Every part is tried, and the
/// first failure is returned.
///
/// # Errors
/// [`ClientError::Transport`] on storage failure.
pub async fn forget_device(
    secrets: &(dyn SecretStore + Send + Sync),
    vault_id: VaultId,
) -> Result<(), ClientError> {
    let mut failed = Ok(());
    // Not "recovering": a restore of this library with another server writes it before this
    // device is tied there.
    for part in [
        "identity",
        "vault-key",
        "roster",
        "removed",
        "head",
        "pending",
        "kept",
    ] {
        let deleted = secrets.delete(&secret_key(vault_id, part)).await;
        failed = failed.and(deleted);
    }
    Ok(failed?)
}

/// The `vault-key` record in the secret store.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredKeys {
    wrap: String,
    recovery: String,
    #[serde(default)]
    recovery_from: Option<String>,
    links: Vec<String>,
    record: Option<String>,
    #[serde(default)]
    trust: StoredTrust,
    #[serde(default)]
    newer_missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recover: Option<RecoverChoice>,
}

/// [`KeyTrust`] as saved, with base64url fingerprints and hashes.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct StoredTrust {
    #[serde(default)]
    removed: Vec<String>,
    #[serde(default)]
    made: Vec<String>,
    #[serde(default)]
    history: Option<StoredHistory>,
}

/// [`HistoryStart`] as saved.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredHistory {
    epoch: u16,
    root: String,
    hash: String,
    signer: String,
}

impl From<&KeyTrust> for StoredTrust {
    fn from(trust: &KeyTrust) -> Self {
        Self {
            removed: trust.removed.iter().map(|fp| b64_encode(fp)).collect(),
            made: trust.made.iter().map(|fp| b64_encode(fp)).collect(),
            history: trust.history.map(|start| StoredHistory {
                epoch: start.epoch,
                root: start.root.blob_id.to_string(),
                hash: b64_encode(&start.root.hash),
                signer: b64_encode(&start.signer),
            }),
        }
    }
}

impl StoredTrust {
    fn open(&self) -> Result<KeyTrust, ClientError> {
        let mut trust = KeyTrust::default();
        for device in &self.removed {
            trust.removed.insert(decode_array(device)?);
        }
        for device in &self.made {
            trust.made.insert(decode_array(device)?);
        }
        if let Some(start) = &self.history {
            trust.history = Some(HistoryStart {
                epoch: start.epoch,
                root: HistoryRoot {
                    blob_id: start.root.parse().map_err(|_| ClientError::BadResponse)?,
                    hash: decode_array(&start.hash)?,
                },
                signer: decode_array(&start.signer)?,
            });
        }
        Ok(trust)
    }
}

/// Decodes base64url text of exactly `N` bytes.
pub(crate) fn decode_array<const N: usize>(text: &str) -> Result<[u8; N], ClientError> {
    <[u8; N]>::try_from(b64_decode(text)?.as_slice()).map_err(|_| ClientError::BadResponse)
}

impl core::fmt::Debug for VaultSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VaultSession")
            .field("vault_id", &self.vault_id.to_string())
            .field("epoch", &self.epoch)
            .field("head_manifest_id", &self.head_manifest_id)
            .field("identity", &self.identity)
            .field("roster", &self.roster)
            .field("vault_key", &"REDACTED")
            .finish_non_exhaustive()
    }
}

/// The parts of a [`PreparedVault`] that nothing else stores (see [`Client::keep_prepared`]).
#[derive(serde::Deserialize)]
struct KeptPrepared {
    key: String,
    blob: String,
    snapshot: String,
    slot: String,
    enrol: String,
}

/// A prepared vault creation: the session plus the recovery key shown to
/// the person exactly once, before any network call has happened. The app
/// shows the key, gets confirmation it was kept, then calls
/// [`Client::commit_create`]. The recovery key is stored only while the copy waits to be
/// turned on, and only when asked ([`Client::keep_prepared`]).
pub struct PreparedVault {
    /// The creator session (identity and vault key already stored locally).
    pub session: VaultSession,
    /// The generated recovery key.
    pub recovery_key: RecoveryKey,
    /// Snapshot blob id chosen at prepare time: commit retries reuse it
    /// (verification N2), so a repeat commit cannot publish a second root.
    pub snapshot_blob_id: delu_crypt::BlobId,
    /// The sealed creation snapshot, sealed once at prepare time and
    /// resent byte-for-byte by every commit attempt.
    pub snapshot_sealed: Vec<u8>,
    /// The recovery slot and its public keys, sealed once: the devices keep
    /// the recovery public key of exactly this slot.
    pub slot: SealedSlot,
}

/// In-progress QR pairing on the joiner side. The ephemeral secret and pair
/// key live only in memory until collection; never persist this.
pub struct JoinProgress {
    /// Session context (vault + pairing id).
    pub ctx: PairContext,
    /// The invitation (server, secret, approver fingerprint).
    pub invite: PairingInvite,
    /// The joiner's ephemeral X25519 secret for this pairing.
    pub ephemeral_secret: StaticSecret,
    /// The pair key derived from the QR secret.
    pub pair_key: Zeroizing<[u8; 32]>,
}

/// In-progress manual pairing on the joiner side (memory only, as above).
pub struct ManualJoinProgress {
    /// Session context.
    pub ctx: PairContext,
    /// The approver hello the joiner fetched.
    pub hello: ApproverHello,
    /// The joiner's ephemeral X25519 secret for this pairing.
    pub ephemeral_secret: StaticSecret,
    /// The PAKE session key both sides derived.
    pub pake_key: Zeroizing<[u8; 32]>,
    /// This device's PAKE message, as posted: what proves to the server that
    /// it is the new side of the invite.
    pub msg_a: Vec<u8>,
    /// The joiner's Ed25519 public key.
    pub joiner_ed_public: [u8; 32],
    /// The joiner's static X25519 public key.
    pub joiner_x25519_public: [u8; 32],
}

/// The approver's side of a manual pairing, between PAKE start and finish.
/// Single-use: `finish` consumes it.
pub struct ManualApprover {
    state: Spake2Responder,
    ctx: PairContext,
}

impl ManualApprover {
    /// The session context this state belongs to.
    #[must_use]
    pub const fn ctx(&self) -> PairContext {
        self.ctx
    }

    /// Finishes the PAKE from the joiner's initiator message.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] for a malformed or wrong-side message.
    pub fn finish(self, msg_a: &[u8]) -> Result<Zeroizing<[u8; 32]>, ClientError> {
        Ok(Spake2Pake::finish_responder(self.state, msg_a)?)
    }
}

fn secret_key(vault_id: VaultId, part: &str) -> String {
    format!("delu-sync/{vault_id}/{part}")
}

// URL-safe base64 without padding is the wire encoding everywhere (one
// definition in `delu-crypt`); this wrapper only maps its error.
pub(crate) fn b64_decode(text: &str) -> Result<Vec<u8>, ClientError> {
    crypt_b64_decode(text).map_err(|_| ClientError::BadResponse)
}

fn decode32_zeroizing(text: &str) -> Result<Zeroizing<[u8; 32]>, ClientError> {
    let bytes = Zeroizing::new(b64_decode(text)?);
    if bytes.len() != 32 {
        return Err(ClientError::BadResponse);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// What the recovery key signs over a challenge, for one route.
type SignByKey =
    fn(&RecoveryWrappingKey, VaultId, &[u8; 32]) -> Result<[u8; 64], delu_crypt::Error>;

/// The ceremony client: one device's view of one server, over ports. The
/// RNG is generic (not a trait object) because `delu-crypt`'s generators
/// are generic over `R: RandomSource`; concrete adapters pass directly.
pub struct Client<'a, R: RandomSource + Send> {
    http: &'a (dyn HttpClient + Send + Sync),
    secrets: &'a (dyn SecretStore + Send + Sync),
    clock: &'a (dyn Clock + Send + Sync),
    config: ClientConfig,
    rng: &'a mut R,
}

impl<'a, R: RandomSource + Send> Client<'a, R> {
    /// Builds a client over the given ports and configuration, validating
    /// the server origin (`https`, or loopback `http` for local dev).
    ///
    /// # Errors
    /// [`ClientError::Qr`] when the origin is not https/loopback or carries
    /// a path/query/userinfo.
    pub fn try_new(
        http: &'a (dyn HttpClient + Send + Sync),
        secrets: &'a (dyn SecretStore + Send + Sync),
        clock: &'a (dyn Clock + Send + Sync),
        config: ClientConfig,
        rng: &'a mut R,
    ) -> Result<Self, ClientError> {
        crate::qr::validate_server_origin(&config.server_origin)?;
        Ok(Self {
            http,
            secrets,
            clock,
            config,
            rng,
        })
    }

    fn origin(&self) -> &str {
        self.config.server_origin.trim_end_matches('/')
    }

    async fn call(
        &mut self,
        method: HttpMethod,
        path: &str,
        body: &[u8],
        signer: Option<&DeviceIdentity>,
        creation_secret: bool,
    ) -> Result<HttpResponse, ClientError> {
        let mut request =
            HttpRequest::new(method, format!("{}{path}", self.origin())).body(body.to_vec());
        let method_name = match method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            _ => return Err(ClientError::BadResponse),
        };
        if let Some(identity) = signer {
            let mut nonce = [0u8; 16];
            self.rng.fill(&mut nonce)?;
            let now_ms = self.clock.now_ms();
            let fingerprint = device_fingerprint_text(&identity.ed_pub());
            let canonical = canonical_request(
                method_name,
                self.origin(),
                path,
                body,
                now_ms,
                &nonce,
                &fingerprint,
            )?;
            let signature = sign_request(&identity.signing, &canonical);
            request = request
                .header("X-Delu-Device", fingerprint)
                .header("X-Delu-Timestamp", now_ms.to_string())
                .header("X-Delu-Nonce", nonce_text(&nonce))
                .header("X-Delu-Signature", b64_encode(&signature));
        }
        if creation_secret && let Some(secret) = &self.config.creation_secret {
            request = request.header("X-Delu-Creation-Secret", b64_encode(secret.as_bytes()));
        }
        let response = self.http.send(request).await?;
        if response.is_success() {
            // Only an answer that would be used: a refusal says why by itself,
            // and Cloudflare's own pages carry no version.
            let version = response.header("X-Delu-Sync-Version");
            return match version.map(str::parse::<u32>) {
                Some(Ok(version)) if version >= MIN_SERVER_VERSION => Ok(response),
                None if !could_be_a_server(&response.body) => Err(ClientError::NoServer),
                _ => Err(ClientError::OldServer),
            };
        }
        let code = refusal_code(response.status, &response.body).ok_or_else(|| {
            if could_be_a_server(&response.body) {
                ClientError::BadResponse
            } else {
                ClientError::NoServer
            }
        })?;
        if code == "vault_deleting"
            && let Ok(body) = serde_json::from_slice::<serde_json::Value>(&response.body)
            && let Some(deleting) = Deleting::read(&body["error"])
        {
            return Err(ClientError::Deleting(deleting));
        }
        let retry_after_secs = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("Retry-After"))
            .and_then(|(_, value)| value.trim().parse().ok());
        Err(ClientError::Rejected {
            status: response.status,
            code,
            retry_after_secs,
        })
    }

    /// The vault's devices as the server lists them.
    ///
    /// # Errors
    /// [`ClientError`] as for any signed call.
    pub async fn list_devices(
        &mut self,
        identity: &DeviceIdentity,
        vault_id: VaultId,
    ) -> Result<Vec<ListedDevice>, ClientError> {
        let path = format!("/v1/vaults/{vault_id}/devices");
        let reply = self
            .call_json(HttpMethod::Get, &path, b"", Some(identity), false)
            .await?;
        let rows = reply["devices"]
            .as_array()
            .ok_or(ClientError::BadResponse)?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let fingerprint = row["fingerprint"].as_str().filter(|f| !f.is_empty())?;
                Some(ListedDevice {
                    fingerprint: fingerprint.to_owned(),
                    name: row["name"].as_str().unwrap_or_default().to_owned(),
                })
            })
            .collect())
    }

    /// The date a delete made by this device would have now, Unix
    /// milliseconds: a week from the server's time. Changes nothing.
    ///
    /// # Errors
    /// [`ClientError::Deleting`] with the date of a delete already running;
    /// [`ClientError::OldServer`] from a server that tells no time.
    pub async fn delete_date(
        &mut self,
        identity: &DeviceIdentity,
        vault_id: VaultId,
    ) -> Result<i64, ClientError> {
        let found = self.devices_for_key(vault_id, identity).await?;
        found
            .now_ms
            .map(|now_ms| now_ms.saturating_add(DELETE_GRACE_MS))
            .ok_or(ClientError::OldServer)
    }

    /// Deletes the vault on the server, which purges it after the grace (§7.5).
    /// Returns when it is purged, Unix milliseconds.
    ///
    /// # Errors
    /// [`ClientError`] as for any signed call.
    pub async fn delete_vault(
        &mut self,
        identity: &DeviceIdentity,
        vault_id: VaultId,
    ) -> Result<i64, ClientError> {
        let path = format!("/v1/vaults/{vault_id}");
        let reply = self
            .call_json(HttpMethod::Delete, &path, b"", Some(identity), false)
            .await?;
        reply["purge_after_ms"]
            .as_i64()
            .ok_or(ClientError::BadResponse)
    }

    /// Takes back a delete still within its grace.
    ///
    /// # Errors
    /// [`ClientError`] as for any signed call.
    pub async fn cancel_delete(
        &mut self,
        identity: &DeviceIdentity,
        vault_id: VaultId,
    ) -> Result<(), ClientError> {
        let path = format!("/v1/vaults/{vault_id}/cancel-delete");
        self.call(HttpMethod::Post, &path, b"{}", Some(identity), false)
            .await
            .map(drop)
    }

    /// Signed-call entry point for the sync engine (same crate).
    pub(crate) async fn call_for_engine(
        &mut self,
        method: HttpMethod,
        path: &str,
        body: &[u8],
        signer: Option<&DeviceIdentity>,
        creation_secret: bool,
    ) -> Result<HttpResponse, ClientError> {
        self.call(method, path, body, signer, creation_secret).await
    }
    pub(crate) async fn call_json(
        &mut self,
        method: HttpMethod,
        path: &str,
        body: &[u8],
        signer: Option<&DeviceIdentity>,
        creation_secret: bool,
    ) -> Result<serde_json::Value, ClientError> {
        let response = self
            .call(method, path, body, signer, creation_secret)
            .await?;
        serde_json::from_slice(&response.body).map_err(|_| ClientError::BadResponse)
    }

    /// Stores a newly enrolled device: identity, keys and the rollback
    /// anchor, and no device list from an earlier enrolment.
    async fn save_device(
        &mut self,
        session: &VaultSession,
        anchor: Option<BlobId>,
    ) -> Result<(), ClientError> {
        let vault_id = session.vault_id;
        session
            .identity
            .save_seeds(self.secrets, vault_id, "identity")
            .await?;
        // Nothing left from a recovery applies to this enrolment.
        self.secrets
            .delete(&secret_key(vault_id, "recovering"))
            .await?;
        self.save_keys(
            vault_id,
            &session.identity,
            session.epoch,
            &session.vault_key,
            &session.recovery_public,
            session.recovery_from.as_deref(),
            &session.links,
            session.record.as_deref(),
            &session.trust,
            session.newer_missing,
            session.recover.as_ref(),
        )
        .await?;
        self.secrets.delete(&secret_key(vault_id, "roster")).await?;
        // The rollback anchor is persisted with the device record at
        // enrolment (RC8, §7.4): the creation snapshot for the creator,
        // the head signed into the wrap for a joiner. No anchor clears
        // any stale one (recovery enrols with none).
        match anchor {
            Some(id) => {
                self.secrets
                    .set(
                        &secret_key(vault_id, "head"),
                        SecretValue::new(id.to_string()),
                    )
                    .await?;
            }
            None => {
                self.secrets.delete(&secret_key(vault_id, "head")).await?;
            }
        }
        Ok(())
    }

    /// Writes every key in one record.
    // Reason: the parts of the record, written together.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn save_keys(
        &mut self,
        vault_id: VaultId,
        identity: &DeviceIdentity,
        epoch: u16,
        vault_key: &VaultKey,
        recovery_public: &[u8; 32],
        recovery_from: Option<&str>,
        links: &[KeyChainLink],
        record: Option<&str>,
        trust: &KeyTrust,
        newer_missing: bool,
        recover: Option<&RecoverChoice>,
    ) -> Result<(), ClientError> {
        let wrapped = wrap_vault_key_self(self.rng, vault_id, epoch, vault_key, &identity.x_pub())?;
        let stored = StoredKeys {
            wrap: b64_encode(&wrapped),
            recovery: b64_encode(recovery_public),
            recovery_from: recovery_from.map(str::to_owned),
            links: links.iter().map(|l| b64_encode(l.as_bytes())).collect(),
            record: record.map(str::to_owned),
            trust: trust.into(),
            newer_missing,
            recover: recover.cloned(),
        };
        let text = serde_json::to_string(&stored).map_err(|_| ClientError::BadResponse)?;
        self.secrets
            .set(&secret_key(vault_id, "vault-key"), SecretValue::new(text))
            .await?;
        Ok(())
    }

    /// Follows the server's keys from `session` and saves them if they moved.
    ///
    /// # Errors
    /// As [`Client::follow_keys`], and [`ClientError::Transport`] when the
    /// secret store fails.
    pub(crate) async fn catch_up(
        &mut self,
        session: &mut VaultSession,
        since: &str,
        known: &[crate::manifest::RosterEntry],
    ) -> Result<(), ClientError> {
        // The record that stopped the recovery is still there.
        if session.newer_missing {
            return Ok(());
        }
        let keys = self
            .follow_keys(
                session,
                Follow {
                    since,
                    known,
                    rewind: false,
                    recovery: None,
                },
            )
            .await?;
        if keys.epoch != session.epoch
            || keys.record != session.record
            || keys.links != session.links
            || keys.trust != session.trust
        {
            self.adopt_keys(session, keys).await?;
        }
        Ok(())
    }

    pub(crate) fn rng(&mut self) -> &mut R {
        self.rng
    }

    pub(crate) fn new_vault_key(&mut self) -> Result<VaultKey, ClientError> {
        Ok(VaultKey::generate(self.rng)?)
    }

    /// This device's entry as it is added to a vault now.
    fn new_own_entry(&self, identity: &DeviceIdentity) -> crate::manifest::RosterEntry {
        own_roster_entry(identity, &self.config.device_name).added_at(self.clock.now_ms())
    }

    /// Persists the session's verified roster (`roster/<vault>`), so an
    /// approver's roster survives restart (verification N3).
    async fn save_roster(
        &mut self,
        vault_id: VaultId,
        roster: &[crate::manifest::RosterEntry],
    ) -> Result<(), ClientError> {
        let text = serde_json::to_string(roster).map_err(|_| ClientError::BadResponse)?;
        self.secrets
            .set(&secret_key(vault_id, "roster"), SecretValue::new(text))
            .await?;
        Ok(())
    }

    /// Keeps `head` as the rollback anchor of a device that joined with none
    /// (recovery): it signs it into the wrap of a device it adds.
    pub(crate) async fn keep_anchor(
        &mut self,
        session: &mut VaultSession,
        head: BlobId,
    ) -> Result<(), ClientError> {
        self.secrets
            .set(
                &secret_key(session.vault_id, "head"),
                SecretValue::new(head.to_string()),
            )
            .await?;
        session.head_manifest_id = Some(head);
        Ok(())
    }

    /// The devices this one knows were removed (`removed/<vault>`): a server
    /// restored from an older backup lets them in again.
    pub(crate) async fn removed_devices(
        &self,
        vault_id: VaultId,
    ) -> Result<Vec<RemovedDevice>, ClientError> {
        match self.secrets.get(&secret_key(vault_id, "removed")).await? {
            Some(value) => {
                serde_json::from_str(value.expose()).map_err(|_| ClientError::BadResponse)
            }
            None => Ok(Vec::new()),
        }
    }

    /// Takes back removals only heard of, in a history the server lost.
    pub(crate) async fn unhear_removed(
        &mut self,
        vault_id: VaultId,
        back: &[String],
    ) -> Result<(), ClientError> {
        if back.is_empty() {
            return Ok(());
        }
        let mut removed = self.removed_devices(vault_id).await?;
        removed.retain(|device| !back.contains(&device.fingerprint));
        let text = serde_json::to_string(&removed).map_err(|_| ClientError::BadResponse)?;
        let key = secret_key(vault_id, "removed");
        Ok(self.secrets.set(&key, SecretValue::new(text)).await?)
    }

    /// Records removals and drops those devices from the session's list, so
    /// that no later key is wrapped to them. A removed device never comes
    /// back under the same keys: joining again makes new ones.
    pub(crate) async fn note_removed(
        &mut self,
        session: &mut VaultSession,
        gone: Vec<RemovedDevice>,
    ) -> Result<(), ClientError> {
        if gone.is_empty() {
            return Ok(());
        }
        let mut removed = self.removed_devices(session.vault_id).await?;
        for device in gone {
            match removed
                .iter_mut()
                .find(|d| d.fingerprint == device.fingerprint)
            {
                // A device removed a second time has left the list: keep its name.
                Some(old) if old.name.is_empty() => old.name = device.name,
                Some(_) => {}
                None => removed.push(device),
            }
        }
        let text = serde_json::to_string(&removed).map_err(|_| ClientError::BadResponse)?;
        self.secrets
            .set(
                &secret_key(session.vault_id, "removed"),
                SecretValue::new(text),
            )
            .await?;
        session
            .roster
            .retain(|r| !removed.iter().any(|d| d.fingerprint == r.fingerprint));
        self.save_roster(session.vault_id, &session.roster).await
    }

    /// Loads a stored session for `vault_id`, if this device has one.
    ///
    /// # Errors
    /// [`ClientError::Transport`] or [`ClientError::BadResponse`] on a
    /// partial or malformed stored record.
    pub async fn load_session(
        &mut self,
        vault_id: VaultId,
    ) -> Result<Option<VaultSession>, ClientError> {
        // A prepared-but-uncommitted vault never loads as enrolled (N1).
        if self
            .secrets
            .get(&secret_key(vault_id, "pending"))
            .await?
            .is_some()
        {
            return Ok(None);
        }
        self.stored_session(vault_id).await
    }

    /// Keeps a prepared copy, its recovery key included, in the secret store, so that
    /// the key a person was shown still works after "Not now" or a restart. The caller
    /// remembers the vault id, and calls [`Client::forget_kept`] once sync is on;
    /// [`Client::discard_prepared`] removes it too.
    ///
    /// # Errors
    /// [`ClientError::Transport`] on storage failure.
    pub async fn keep_prepared(&mut self, prepared: &PreparedVault) -> Result<(), ClientError> {
        // Never logged or written to a file: it holds the recovery key.
        let text = serde_json::json!({
            "key": prepared.recovery_key.to_code(),
            "blob": prepared.snapshot_blob_id.to_string(),
            "snapshot": b64_encode(&prepared.snapshot_sealed),
            "slot": b64_encode(&prepared.slot.slot),
            "enrol": b64_encode(&prepared.slot.enrol_public),
        })
        .to_string();
        let key = secret_key(prepared.session.vault_id, "kept");
        Ok(self.secrets.set(&key, SecretValue::new(text)).await?)
    }

    /// The copy [`Client::keep_prepared`] kept for `vault_id`, if there is one.
    ///
    /// # Errors
    /// [`ClientError`] on storage failure or a malformed stored record.
    pub async fn kept_prepared(
        &mut self,
        vault_id: VaultId,
    ) -> Result<Option<PreparedVault>, ClientError> {
        let Some(stored) = self.secrets.get(&secret_key(vault_id, "kept")).await? else {
            return Ok(None);
        };
        let kept: KeptPrepared =
            serde_json::from_str(stored.expose()).map_err(|_| ClientError::BadResponse)?;
        let code = Zeroizing::new(kept.key);
        let Some(mut session) = self.stored_session(vault_id).await? else {
            return Ok(None);
        };
        // As [`Client::prepare_vault`] hands it out: no head until it is committed.
        session.head_manifest_id = None;
        Ok(Some(PreparedVault {
            recovery_key: RecoveryKey::parse(&code).map_err(|_| ClientError::BadResponse)?,
            snapshot_blob_id: kept.blob.parse().map_err(|_| ClientError::BadResponse)?,
            snapshot_sealed: b64_decode(&kept.snapshot)?,
            slot: SealedSlot {
                slot: b64_decode(&kept.slot)?,
                enrol_public: *decode32_zeroizing(&kept.enrol)?,
                recovery_public: session.recovery_public,
            },
            session,
        }))
    }

    /// Removes the kept copy of `vault_id`: sync is on, and the key is the person's alone.
    ///
    /// # Errors
    /// [`ClientError::Transport`] on storage failure.
    pub async fn forget_kept(&mut self, vault_id: VaultId) -> Result<(), ClientError> {
        Ok(self.secrets.delete(&secret_key(vault_id, "kept")).await?)
    }

    /// What this device stored of a vault, whether or not it was committed.
    async fn stored_session(
        &mut self,
        vault_id: VaultId,
    ) -> Result<Option<VaultSession>, ClientError> {
        let stored = self.secrets.get(&secret_key(vault_id, "identity")).await?;
        let wrapped = self.secrets.get(&secret_key(vault_id, "vault-key")).await?;
        let Some(stored) = stored else {
            return if wrapped.is_none() {
                Ok(None)
            } else {
                Err(ClientError::BadResponse)
            };
        };
        // An identity with no wrapped vault key is no session yet (M2):
        // recovery stores the identity before it can check the key.
        let Some(wrapped) = wrapped else {
            return Ok(None);
        };
        let text = stored.expose();
        let (ed_text, x_text) = text.split_once('.').ok_or(ClientError::BadResponse)?;
        let identity = DeviceIdentity::from_seeds(
            &*decode32_zeroizing(ed_text)?,
            &*decode32_zeroizing(x_text)?,
        );
        let roster = match self.secrets.get(&secret_key(vault_id, "roster")).await? {
            Some(value) => {
                serde_json::from_str(value.expose()).map_err(|_| ClientError::BadResponse)?
            }
            None => vec![own_roster_entry(&identity, &self.config.device_name)],
        };
        let head_manifest_id = match self.secrets.get(&secret_key(vault_id, "head")).await? {
            Some(value) => Some(
                value
                    .expose()
                    .parse::<BlobId>()
                    .map_err(|_| ClientError::BadResponse)?,
            ),
            None => None,
        };
        let keys: StoredKeys =
            serde_json::from_str(wrapped.expose()).map_err(|_| ClientError::BadResponse)?;
        let (epoch, vault_key) =
            unwrap_vault_key_self(&identity.x_secret, vault_id, &b64_decode(&keys.wrap)?)?;
        let recovery_public = *decode32_zeroizing(&keys.recovery)?;
        let links = keys
            .links
            .iter()
            .map(|text| -> Result<KeyChainLink, ClientError> {
                Ok(KeyChainLink::parse(b64_decode(text)?)?)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let trust = keys.trust.open()?;
        // A recovered device has no anchor of its own: the root that came with
        // its key is one, for a device it adds.
        let head_manifest_id =
            head_manifest_id.or_else(|| trust.history.map(|start| start.root.blob_id));
        Ok(Some(VaultSession {
            vault_id,
            epoch,
            head_manifest_id,
            roster,
            identity,
            vault_key,
            recovery_public,
            recovery_from: keys.recovery_from,
            links,
            record: keys.record,
            trust,
            newer_missing: keys.newer_missing,
            recover: keys.recover,
        }))
    }

    /// Discards a prepared-but-uncommitted vault's local records (N1).
    ///
    /// # Errors
    /// [`ClientError::Transport`] on storage failure.
    pub async fn discard_prepared(&mut self, vault_id: VaultId) -> Result<(), ClientError> {
        for part in ["pending", "identity", "vault-key", "roster", "head", "kept"] {
            self.secrets.delete(&secret_key(vault_id, part)).await?;
        }
        Ok(())
    }

    /// Finishes or discards a pending vault after restart (N1): asks the
    /// server whether the vault and its first snapshot are there. With both,
    /// the stored session loads; otherwise the prepared records are discarded
    /// and no session is returned. A vault without the snapshot counts as not
    /// made: this device's records pin it, so nothing could ever sync there.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure or a malformed stored record.
    pub async fn finish_pending(
        &mut self,
        vault_id: VaultId,
    ) -> Result<Option<VaultSession>, ClientError> {
        if self
            .secrets
            .get(&secret_key(vault_id, "pending"))
            .await?
            .is_none()
        {
            return self.load_session(vault_id).await;
        }
        let slot_path = format!("/v1/vaults/{vault_id}/slot");
        match self
            .call_json(HttpMethod::Get, &slot_path, b"", None, false)
            .await
        {
            Ok(_) if self.holds_first_snapshot(vault_id).await? => {
                self.secrets
                    .delete(&secret_key(vault_id, "pending"))
                    .await?;
                self.load_session(vault_id).await
            }
            Ok(_) | Err(ClientError::Rejected { status: 404, .. }) => {
                // A kept copy waits for the person: its key is the one they saved.
                if self
                    .secrets
                    .get(&secret_key(vault_id, "kept"))
                    .await?
                    .is_none()
                {
                    self.discard_prepared(vault_id).await?;
                }
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Whether the server holds the first snapshot of a vault this device
    /// prepared, which its saved head names.
    async fn holds_first_snapshot(&mut self, vault_id: VaultId) -> Result<bool, ClientError> {
        let Some(head) = self.secrets.get(&secret_key(vault_id, "head")).await? else {
            return Ok(false);
        };
        let identity = DeviceIdentity::load_or_create(self.secrets, self.rng, vault_id).await?;
        let path = format!("/v1/vaults/{vault_id}/blobs/{}", head.expose());
        match self
            .call(HttpMethod::Get, &path, b"", Some(&identity), false)
            .await
        {
            Ok(_) => Ok(true),
            Err(ClientError::Rejected { status: 404, .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Step one of creating a vault (review I2): generates the identity,
    /// vault key and recovery key and stores them locally, with no network
    /// call. The caller shows the recovery key and confirms the person kept
    /// it before [`Client::commit_create`].
    ///
    /// # Errors
    /// [`ClientError`] on storage or entropy failure.
    pub async fn prepare_vault(&mut self) -> Result<PreparedVault, ClientError> {
        let identity = DeviceIdentity::generate(self.rng)?;
        let vault_id = VaultId::generate(self.rng)?;
        let vault_key = VaultKey::generate(self.rng)?;
        let recovery_key = RecoveryKey::generate(self.rng)?;
        // The creation snapshot id is the creator's rollback anchor
        // (RC8): generated here so save_device persists it with the
        // device record at enrolment, before any round can run.
        let snapshot_blob_id = BlobId::generate(self.rng)?;
        // Pending marker first (verification N1): until commit clears it,
        // load_session reports no session for this vault.
        self.secrets
            .set(&secret_key(vault_id, "pending"), SecretValue::new("1"))
            .await?;
        let slot = delu_crypt::seal_slot_with_public_keys(
            self.rng,
            vault_id,
            1,
            &recovery_key,
            &vault_key,
        )?;
        let session = VaultSession {
            vault_id,
            epoch: 1,
            head_manifest_id: None,
            roster: vec![self.new_own_entry(&identity)],
            identity,
            vault_key,
            recovery_public: slot.recovery_public,
            recovery_from: None,
            links: Vec::new(),
            record: None,
            trust: KeyTrust::default(),
            newer_missing: false,
            recover: None,
        };
        self.save_device(&session, Some(snapshot_blob_id)).await?;
        self.save_roster(vault_id, &session.roster).await?;
        let snapshot = SnapshotManifest {
            v: crate::manifest::MANIFEST_VERSION,
            key_epoch: 1,
            at: self.clock.now_ms(),
            device: device_fingerprint_text(&session.identity.ed_pub()),
            device_name: self.config.device_name.clone(),
            parents: Vec::new(),
            parent_hashes: BTreeMap::new(),
            files: BTreeMap::new(),
            roster: session.roster.clone(),
            left_out: crate::manifest::LeftOut::new(),
            extra: serde_json::Map::new(),
        };
        let envelope = delu_crypt::seal(
            self.rng,
            session.vault_key.as_bytes(),
            Kind::SnapshotManifest,
            1,
            vault_id,
            snapshot_blob_id,
            &snapshot.encode(),
        )?;
        let (snapshot_sealed, _) = sign_change(
            &session.identity.signing,
            vault_id,
            snapshot_blob_id,
            envelope,
        )?;
        Ok(PreparedVault {
            session,
            recovery_key,
            snapshot_blob_id,
            snapshot_sealed,
            slot,
        })
    }

    /// Step two of creating a vault: posts the vault (treating a
    /// `409 vault_exists` for this device's own signed request as already
    /// created, so a lost response resumes cleanly) and publishes the first
    /// roster snapshot. Repeatable after any later failure: every attempt
    /// resends the prepare-time sealed snapshot byte-for-byte. No other
    /// snapshot is published by a ceremony (RC8): the engine owns every
    /// later snapshot.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn commit_create(
        &mut self,
        prepared: &mut PreparedVault,
    ) -> Result<BlobId, ClientError> {
        let identity = &prepared.session.identity;
        let vault_id = prepared.session.vault_id;
        let body = serde_json::json!({
            "vault_id": vault_id.to_string(),
            "ed_pub": b64_encode(&identity.ed_pub()),
            "x25519_pub": b64_encode(&identity.x_pub()),
            "slot": b64_encode(&prepared.slot.slot),
            "enrol_pub": b64_encode(&prepared.slot.enrol_public),
            "recovery_pub": b64_encode(&prepared.session.recovery_public),
        })
        .to_string()
        .into_bytes();
        match self
            .call(HttpMethod::Post, "/v1/vaults", &body, Some(identity), true)
            .await
        {
            Ok(_) => {}
            Err(ClientError::Rejected {
                status: 409, code, ..
            }) if code == "vault_exists" => {}
            Err(e) => return Err(e),
        }
        // Publish the prepare-time sealed snapshot byte-for-byte: a retry
        // after a lost response reuses the same blob id and bytes, so the
        // server answers ExistsSame instead of a second root (N2).
        let snapshot_path = format!("/v1/vaults/{vault_id}/blobs/{}", prepared.snapshot_blob_id);
        self.call(
            HttpMethod::Put,
            &snapshot_path,
            &prepared.snapshot_sealed,
            Some(identity),
            false,
        )
        .await?;
        self.secrets
            .delete(&secret_key(vault_id, "pending"))
            .await?;
        // Persist the creator anchor with the device record (RC8); the
        // session field alone would not survive a restart.
        self.secrets
            .set(
                &secret_key(vault_id, "head"),
                SecretValue::new(prepared.snapshot_blob_id.to_string()),
            )
            .await?;
        prepared.session.head_manifest_id = Some(prepared.snapshot_blob_id);
        Ok(prepared.snapshot_blob_id)
    }

    /// Opens the slot with the recovery key: the first vault key and the key
    /// that answers for recovery. A wrong recovery key fails here.
    async fn open_recovery(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<(u16, VaultKey, RecoveryWrappingKey), ClientError> {
        let slot_path = format!("/v1/vaults/{vault_id}/slot");
        let slot_json = self
            .call_json(HttpMethod::Get, &slot_path, b"", None, false)
            .await?;
        let slot_text = slot_json["slot"].as_str().ok_or(ClientError::BadResponse)?;
        let slot = b64_decode(slot_text)?;
        Ok(open_slot(vault_id, recovery_key, &slot)?)
    }

    /// The server's one-time challenge for a signature of the recovery key.
    async fn recovery_challenge(
        &mut self,
        vault_id: VaultId,
    ) -> Result<([u8; 32], i64), ClientError> {
        let path = format!("/v1/vaults/{vault_id}/recovery-challenge");
        let json = self
            .call_json(HttpMethod::Get, &path, b"", None, false)
            .await?;
        let text = json["challenge"].as_str().ok_or(ClientError::BadResponse)?;
        let expires_at_ms = json["expires_at_ms"]
            .as_i64()
            .ok_or(ClientError::BadResponse)?;
        Ok((decode_array(text)?, expires_at_ms))
    }

    /// The recovery key as a signer: on no device list, it signs no change,
    /// and reads what the key may read.
    fn key_reader(
        wrapping: &RecoveryWrappingKey,
        vault_id: VaultId,
    ) -> Result<DeviceIdentity, ClientError> {
        Ok(DeviceIdentity {
            signing: enrol_signing_key(wrapping, vault_id)?,
            x_secret: recovery_wrap_secret(wrapping, vault_id)?,
        })
    }

    /// What the server answers the recovery key about the devices.
    async fn devices_for_key(
        &mut self,
        vault_id: VaultId,
        reader: &DeviceIdentity,
    ) -> Result<DevicesForKey, ClientError> {
        let path = format!("/v1/vaults/{vault_id}/devices");
        let reply = self
            .call_json(HttpMethod::Get, &path, b"", Some(reader), false)
            .await?;
        let rows = reply["devices"]
            .as_array()
            .ok_or(ClientError::BadResponse)?;
        Ok(DevicesForKey {
            rows: rows.clone(),
            deleting: Deleting::read(&reply["deleting"]),
            now_ms: reply["now_ms"].as_i64(),
        })
    }

    /// The server's key epoch and the record that started it: whether the
    /// records moved.
    async fn key_head(
        &mut self,
        vault_id: VaultId,
        signer: &DeviceIdentity,
    ) -> Result<(u64, Option<String>), ClientError> {
        let path = format!("/v1/vaults/{vault_id}/changes?since=0&limit=1");
        let reply = self
            .call_json(HttpMethod::Get, &path, b"", Some(signer), false)
            .await?;
        let epoch = reply["epoch"].as_u64().ok_or(ClientError::BadResponse)?;
        Ok((epoch, reply["record"].as_str().map(str::to_owned)))
    }

    /// The date a delete made with the recovery key would have now, Unix
    /// milliseconds: the running one's, or a week from the server's time.
    /// Changes nothing, and reads no list.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] when the recovery key is wrong; transport errors
    /// and server refusals.
    pub async fn recovery_delete_date(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<i64, ClientError> {
        let (_, _, wrapping) = self.open_recovery(vault_id, recovery_key).await?;
        let reader = Self::key_reader(&wrapping, vault_id)?;
        let found = self.devices_for_key(vault_id, &reader).await?;
        match (found.deleting, found.now_ms) {
            (Some(deleting), _) => Ok(deleting.purge_after_ms),
            (None, Some(now_ms)) => Ok(now_ms.saturating_add(DELETE_GRACE_MS)),
            (None, None) => Err(ClientError::OldServer),
        }
    }

    /// Reads, with the recovery key alone, what Recover would act on: the
    /// devices to choose from and a delete running. Changes nothing.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] when the recovery key is wrong; transport errors
    /// and server refusals.
    pub async fn look(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<Recoverable, ClientError> {
        let (epoch, vault_key, wrapping) = self.open_recovery(vault_id, recovery_key).await?;
        let secret = recovery_wrap_secret(&wrapping, vault_id)?;
        let reader = Self::key_reader(&wrapping, vault_id)?;
        let DevicesForKey { rows, deleting, .. } = self.devices_for_key(vault_id, &reader).await?;
        let own = match self.secrets.get(&secret_key(vault_id, "identity")).await? {
            Some(_) => Some(device_fingerprint_text(
                &DeviceIdentity::load_or_create(self.secrets, self.rng, vault_id)
                    .await?
                    .ed_pub(),
            )),
            None => None,
        };
        // So is the spare one of a try that stopped before it was saved.
        let spare = match self
            .secrets
            .get(&secret_key(vault_id, "recovering"))
            .await?
        {
            Some(_) => Some(device_fingerprint_text(
                &DeviceIdentity::load_or_create_at(self.secrets, self.rng, vault_id, "recovering")
                    .await?
                    .ed_pub(),
            )),
            None => None,
        };
        let session = VaultSession {
            vault_id,
            epoch,
            head_manifest_id: None,
            roster: Vec::new(),
            identity: reader,
            vault_key,
            recovery_public: wrap_public_bytes(&secret),
            recovery_from: None,
            links: Vec::new(),
            record: None,
            trust: KeyTrust::default(),
            newer_missing: false,
            recover: None,
        };
        let keys = match self.follow_from_first(&session, &secret).await {
            Ok(keys) => keys,
            Err(ClientError::Crypto(_) | ClientError::Manifest(_) | ClientError::BadResponse) => {
                return Ok(Recoverable {
                    devices: None,
                    deleting,
                });
            }
            Err(error) => return Err(error),
        };
        let mut devices = Vec::new();
        for row in &rows {
            let fingerprint = row["fingerprint"]
                .as_str()
                .ok_or(ClientError::BadResponse)?;
            if own.as_deref() == Some(fingerprint) || spare.as_deref() == Some(fingerprint) {
                continue;
            }
            let entries = || {
                keys.listed
                    .iter()
                    .filter(|entry| entry.fingerprint == fingerprint)
            };
            let name = keys
                .self_named
                .iter()
                .rev()
                .find(|(of, _)| of == fingerprint)
                .map(|(_, name)| name.clone())
                .or_else(|| entries().map(|entry| entry.name.clone()).next_back())
                .filter(|name| !name.is_empty());
            // The newest entry the device signed itself, under the name shown.
            let entry = entries()
                .rfind(|entry| signed_its_wrap_key(entry) && entry_fingerprint(entry).is_some())
                .map(|entry| {
                    let mut entry = entry.clone();
                    if let Some(name) = &name {
                        entry.name.clone_from(name);
                    }
                    entry
                });
            devices.push(RecoverableDevice {
                fingerprint: fingerprint.to_owned(),
                name,
                added_ms: row["added_ms"].as_i64().ok_or(ClientError::BadResponse)?,
                entry,
            });
        }
        devices.sort_by(|a, b| (a.added_ms, &a.fingerprint).cmp(&(b.added_ms, &b.fingerprint)));
        Ok(Recoverable {
            devices: Some(devices),
            deleting,
        })
    }

    /// Recovers with the recovery key the person enters (a wrong key fails
    /// before any enrolment): enrols this device, signs out every device but
    /// it and those in `stays`, and cancels a delete that is running. Does not
    /// publish a manifest or change the key: the session says in `recover` that
    /// the change is owed, and
    /// [`SyncEngine::change_key_after_recover`](crate::engine::SyncEngine::change_key_after_recover)
    /// makes it, as every round and first-sync check does first.
    ///
    /// `stays` are the entries [`Client::look`] returned for the devices the
    /// person kept. They are what the new key is wrapped to, so nothing read
    /// afterwards adds a device or drops one.
    ///
    /// Everything that can be checked is read before anyone is signed out. The
    /// new identity is saved before the keys, so a stop between the two leaves
    /// a state the same call finishes.
    ///
    /// The session says `newer_missing` when a record after the first key
    /// does not open: the library is read up to the one before it, and no key
    /// change is owed, as none can be made.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] ([`delu_crypt::Error::Authentication`]) when the
    /// recovery key is wrong; [`ClientError::Unfinished`] when the server may
    /// have taken it and the rest failed (the same call again finishes it);
    /// other variants as [`Client::prepare_vault`], with nothing changed.
    pub async fn recover(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
        stays: &[crate::manifest::RosterEntry],
    ) -> Result<VaultSession, ClientError> {
        let (epoch, vault_key, wrapping) = self.open_recovery(vault_id, recovery_key).await?;
        let secret = recovery_wrap_secret(&wrapping, vault_id)?;
        let kept = stays
            .iter()
            .map(|entry| {
                entry_fingerprint(entry)
                    .filter(|_| signed_its_wrap_key(entry))
                    .map(|(fingerprint, _)| fingerprint)
                    .ok_or(ClientError::WrongState("that device cannot be kept"))
            })
            .collect::<Result<Vec<[u8; 16]>, _>>()?;
        // A device that was enrolled before comes back with new keys: once
        // removed, its old ones stay out for good. They are made beside the
        // old ones, and used again after a lost reply, as is the identity of
        // a first try on a device that had none.
        let enrolled = self
            .secrets
            .get(&secret_key(vault_id, "vault-key"))
            .await?
            .is_some();
        let part = if enrolled { "recovering" } else { "identity" };
        let identity =
            DeviceIdentity::load_or_create_at(self.secrets, self.rng, vault_id, part).await?;
        // The slot holds the first key. Every key since is in the records,
        // wrapped to the recovery key too.
        let mut session = VaultSession {
            vault_id,
            epoch,
            head_manifest_id: None,
            roster: Vec::new(),
            identity: Self::key_reader(&wrapping, vault_id)?,
            vault_key,
            recovery_public: wrap_public_bytes(&secret),
            recovery_from: None,
            links: Vec::new(),
            record: None,
            trust: KeyTrust::default(),
            newer_missing: false,
            recover: None,
        };
        let rows = self
            .devices_for_key(vault_id, &session.identity)
            .await?
            .rows;
        let head = self.key_head(vault_id, &session.identity).await?;
        let keys = self.follow_from_first(&session, &secret).await?;
        let kept_text: Vec<String> = kept.iter().map(|fp| b64_encode(fp)).collect();
        let out = left_out_of(&rows, &keys.listed, &kept_text, &identity)?;

        // A library that opens only in part cannot have its key changed: the
        // server is told not to hold the others for a change.
        let owes_change = !keys.newer_missing;
        self.ask_to_recover(
            vault_id,
            &wrapping,
            &identity,
            (&kept_text, &kept, owes_change),
            part,
        )
        .await?;

        session.roster = vec![self.new_own_entry(&identity)];
        session.identity = identity;
        let choice = RecoverChoice {
            from: 0,
            stays: stays.to_vec(),
            out,
        };
        self.settle_recovery(&mut session, &secret, (head, keys), choice, enrolled)
            .await
            .map_err(unfinished)?;
        Ok(session)
    }

    /// The keys the records lead to from the first one, read as the recovery
    /// key reads them.
    async fn follow_from_first(
        &mut self,
        session: &VaultSession,
        secret: &StaticSecret,
    ) -> Result<Keys, ClientError> {
        let follow = Follow {
            since: "0",
            known: &[],
            rewind: false,
            recovery: Some(secret),
        };
        self.follow_keys(session, follow).await
    }

    /// Sends the request that recovers, and once more when its reply is lost.
    async fn ask_to_recover(
        &mut self,
        vault_id: VaultId,
        wrapping: &RecoveryWrappingKey,
        identity: &DeviceIdentity,
        (keep, kept, owes_change): (&[String], &[[u8; 16]], bool),
        part: &str,
    ) -> Result<(), ClientError> {
        let path = format!("/v1/vaults/{vault_id}/devices/recovery");
        let mut sent = false;
        loop {
            // Nothing has been sent yet, or the first try may have been taken.
            let after = |error: ClientError| if sent { unfinished(error) } else { error };
            let (challenge, expires_at_ms) =
                self.recovery_challenge(vault_id).await.map_err(after)?;
            let signature = sign_recover(
                wrapping,
                vault_id,
                &challenge,
                &identity.ed_pub(),
                &identity.x_pub(),
                kept,
            )?;
            let body = serde_json::json!({
                "ed_pub": b64_encode(&identity.ed_pub()),
                "x25519_pub": b64_encode(&identity.x_pub()),
                "keep": keep,
                "owes_change": owes_change,
                "signature": b64_encode(&signature),
                "expires_at_ms": expires_at_ms,
                "scope": "admin",
            })
            .to_string()
            .into_bytes();
            let Err(error) = self
                .call_json(HttpMethod::Post, &path, &body, None, false)
                .await
            else {
                return Ok(());
            };
            // Removed before its enrolment reply arrived: these keys stay
            // out, so the next try makes new ones.
            if matches!(&error, ClientError::Rejected { code, .. } if code == "device_removed") {
                self.secrets.delete(&secret_key(vault_id, part)).await?;
            }
            // The reply may be what was lost: the same request again.
            if !sent && matches!(error, ClientError::Transport(_)) {
                sent = true;
                continue;
            }
            return Err(if refused(&error) {
                after(error)
            } else {
                unfinished(error)
            });
        }
    }

    /// Saves this device's place after the server took a Recover: the new
    /// identity, then the keys with the choice in one entry, then drops the
    /// spare identity. A stop anywhere leaves either the old state or one that
    /// the same Recover finishes.
    async fn settle_recovery(
        &mut self,
        session: &mut VaultSession,
        secret: &StaticSecret,
        (head, mut keys): ((u64, Option<String>), Keys),
        mut choice: RecoverChoice,
        enrolled: bool,
    ) -> Result<(), ClientError> {
        let vault_id = session.vault_id;
        // The records may have moved since they were read: only then are the
        // lists read again.
        if self.key_head(vault_id, &session.identity).await? != head {
            keys = self.follow_from_first(session, secret).await?;
        }
        // A library opened only in part cannot have its key changed.
        choice.from = keys.epoch;
        session.recover = (!keys.newer_missing).then_some(choice);
        // Nothing from an earlier enrolment: no anchor (recovery has none)
        // and no device list but this device.
        self.secrets.delete(&secret_key(vault_id, "head")).await?;
        if enrolled {
            session
                .identity
                .save_seeds(self.secrets, vault_id, "identity")
                .await?;
        }
        self.save_roster(vault_id, &session.roster).await?;
        self.adopt_keys(session, keys).await?;
        if enrolled {
            self.secrets
                .delete(&secret_key(vault_id, "recovering"))
                .await?;
        }
        Ok(())
    }

    /// Deletes the library with the recovery key: gone after the grace, and
    /// only the key takes that back, by [`Client::keep_with_recovery_key`] or
    /// [`Client::recover`]. Returns when the server purges it, Unix
    /// milliseconds. Needs no enrolled device.
    ///
    /// # Errors
    /// [`ClientError::Unfinished`] when the server may have taken it; otherwise
    /// as [`Client::look`], with nothing changed.
    pub async fn delete_with_recovery_key(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<i64, ClientError> {
        let (_, _, wrapping) = self.open_recovery(vault_id, recovery_key).await?;
        self.key_delete(vault_id, &wrapping).await
    }

    /// Takes back a delete that is running, with the recovery key, and does
    /// nothing else: no device is signed out and none is added.
    ///
    /// # Errors
    /// As [`Client::delete_with_recovery_key`].
    pub async fn keep_with_recovery_key(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<(), ClientError> {
        let (_, _, wrapping) = self.open_recovery(vault_id, recovery_key).await?;
        self.signed_by_key(vault_id, &wrapping, "recovery-cancel", sign_recovery_cancel)
            .await
            .map(drop)
    }

    async fn key_delete(
        &mut self,
        vault_id: VaultId,
        wrapping: &RecoveryWrappingKey,
    ) -> Result<i64, ClientError> {
        let reply = self
            .signed_by_key(vault_id, wrapping, "recovery-delete", sign_recovery_delete)
            .await?;
        reply["purge_after_ms"]
            .as_i64()
            .ok_or_else(|| unfinished(ClientError::BadResponse))
    }

    /// Posts the recovery key's signature over a fresh challenge to `route`.
    async fn signed_by_key(
        &mut self,
        vault_id: VaultId,
        wrapping: &RecoveryWrappingKey,
        route: &str,
        sign: SignByKey,
    ) -> Result<serde_json::Value, ClientError> {
        let (challenge, expires_at_ms) = self.recovery_challenge(vault_id).await?;
        let signature = sign(wrapping, vault_id, &challenge)?;
        let body = serde_json::json!({
            "signature": b64_encode(&signature),
            "expires_at_ms": expires_at_ms,
        })
        .to_string()
        .into_bytes();
        let path = format!("/v1/vaults/{vault_id}/{route}");
        self.call_json(HttpMethod::Post, &path, &body, None, false)
            .await
            .map_err(|error| {
                if refused(&error) {
                    error
                } else {
                    unfinished(error)
                }
            })
    }

    /// Start over when this device cannot sign the other one out: makes the
    /// new library `prepared`, and then deletes `old` with its recovery key,
    /// so that a failure in between leaves both and never none. Returns when
    /// the old copy is purged.
    ///
    /// # Errors
    /// [`ClientError::Crypto`] when `old_key` is wrong, before anything is made;
    /// otherwise as [`Client::commit_create`]. Safe to run again.
    pub async fn start_over_with_key(
        &mut self,
        prepared: &mut PreparedVault,
        old: VaultId,
        old_key: &RecoveryKey,
    ) -> Result<i64, ClientError> {
        let (_, _, wrapping) = self.open_recovery(old, old_key).await?;
        self.commit_create(prepared).await?;
        self.key_delete(old, &wrapping).await
    }

    /// Opens a pairing session on the server and returns everything the QR
    /// carries. The invite's secret is the only copy until scanned.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn open_pairing(
        &mut self,
        session: &VaultSession,
    ) -> Result<PairingInvite, ClientError> {
        let path = format!("/v1/vaults/{}/pairings", session.vault_id);
        let json = self
            .call_json(
                HttpMethod::Post,
                &path,
                b"{}",
                Some(&session.identity),
                false,
            )
            .await?;
        let pairing_text = json["pairing_id"]
            .as_str()
            .ok_or(ClientError::BadResponse)?;
        let pairing_id: PairingId = pairing_text.parse().map_err(|_| ClientError::BadResponse)?;
        Ok(PairingInvite {
            server_origin: self.origin().to_string(),
            vault_id: session.vault_id,
            pairing_id,
            secret: generate_pairing_secret(self.rng)?,
            approver_fingerprint: session.identity.fingerprint(),
        })
    }

    fn ctx_of(invite: &PairingInvite) -> PairContext {
        PairContext {
            vault_id: invite.vault_id,
            pairing_id: invite.pairing_id,
        }
    }

    /// The joiner side of QR pairing: seals this device's join message to
    /// the session. The returned progress must stay in memory only.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn join_pairing(
        &mut self,
        invite: &PairingInvite,
        identity: &DeviceIdentity,
        device_name: &str,
    ) -> Result<JoinProgress, ClientError> {
        if invite.server_origin.trim_end_matches('/') != self.origin() {
            return Err(ClientError::WrongState("invite names a different server"));
        }
        let ctx = Self::ctx_of(invite);
        let ephemeral_secret = generate_wrap_secret(self.rng)?;
        let pair_key = pair_key(&invite.secret, ctx)?;
        let payload = JoinPayload {
            ed_public: identity.ed_pub(),
            x25519_public: identity.x_pub(),
            wrap_signature: identity.wrap_signature(),
            ephemeral_public: wrap_public_bytes(&ephemeral_secret),
            device_name: device_name.to_string(),
        };
        let sealed = seal_join(self.rng, &pair_key, ctx, &payload)?;
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join",
            invite.vault_id, invite.pairing_id
        );
        let body = serde_json::json!({ "sealed": b64_encode(&sealed) })
            .to_string()
            .into_bytes();
        self.call(HttpMethod::Post, &path, &body, None, false)
            .await?;
        Ok(JoinProgress {
            ctx,
            invite: PairingInvite {
                server_origin: invite.server_origin.clone(),
                vault_id: invite.vault_id,
                pairing_id: invite.pairing_id,
                secret: Zeroizing::new(*invite.secret),
                approver_fingerprint: invite.approver_fingerprint,
            },
            ephemeral_secret,
            pair_key,
        })
    }

    /// Best-effort acknowledgement that the collected wrap is consumed,
    /// signed by this (now enrolled) joining device: the server refuses
    /// an ack from anyone else, so a pairing-id holder cannot delete the
    /// wrap before collection (C02-04 review). Failures are ignored
    /// because the wrap already opened successfully and expires on the
    /// server within its approved lifetime regardless.
    async fn ack_wrap(&mut self, ctx: PairContext, identity: &DeviceIdentity) {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status/ack",
            ctx.vault_id, ctx.pairing_id
        );
        let _ = self
            .call(HttpMethod::Post, &path, b"", Some(identity), false)
            .await;
    }

    /// Collects the wrap once and unwraps it, verifying the joiner keys in
    /// the signed prefix are this device's. `Pending` while no wrap is ready.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no wrap is ready; other variants as
    /// [`Client::prepare_vault`].
    pub async fn collect_pairing(
        &mut self,
        progress: &JoinProgress,
        identity: &DeviceIdentity,
    ) -> Result<VaultSession, ClientError> {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status",
            progress.ctx.vault_id, progress.ctx.pairing_id
        );
        let json = self
            .call_json(HttpMethod::Get, &path, b"", None, false)
            .await?;
        if json["status"].as_str() != Some("ready") {
            return Err(ClientError::Pending);
        }
        let wrap_text = json["sealed_wrap"]
            .as_str()
            .ok_or(ClientError::BadResponse)?;
        let opened = open_wrap(
            &identity.x_secret,
            &progress.ephemeral_secret,
            &identity.ed_pub(),
            &progress.pair_key,
            progress.ctx,
            progress.invite.approver_fingerprint,
            &b64_decode(wrap_text)?,
        )?;
        if opened.joiner_ed_public != identity.ed_pub()
            || opened.joiner_x25519_public != identity.x_pub()
            || opened.joiner_ephemeral_public != wrap_public_bytes(&progress.ephemeral_secret)
        {
            return Err(ClientError::Crypto(delu_crypt::Error::Authentication));
        }
        let approver = b64_encode(&progress.invite.approver_fingerprint);
        let session = self.joined(progress.ctx.vault_id, identity, approver, opened.payload);
        self.save_device(&session, session.head_manifest_id).await?;
        self.ack_wrap(progress.ctx, identity).await;
        Ok(session)
    }

    /// The session a collected wrap gives this joining device.
    fn joined(
        &self,
        vault_id: VaultId,
        identity: &DeviceIdentity,
        approver: String,
        payload: WrapPayload,
    ) -> VaultSession {
        VaultSession {
            vault_id,
            epoch: payload.epoch,
            head_manifest_id: Some(payload.head_manifest_id),
            roster: vec![own_roster_entry(identity, &self.config.device_name)],
            identity: identity.cloned(),
            vault_key: payload.vault_key,
            recovery_public: payload.recovery_public,
            recovery_from: Some(approver),
            links: Vec::new(),
            record: None,
            trust: KeyTrust::default(),
            newer_missing: false,
            recover: None,
        }
    }

    /// The approver polls a session and opens the join message. Returns the
    /// join payload for the approval sheet; nothing is enrolled until
    /// [`Client::approve_pairing`].
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the join lands; other variants as
    /// [`Client::prepare_vault`].
    pub async fn poll_pairing_join(
        &mut self,
        session: &VaultSession,
        invite: &PairingInvite,
    ) -> Result<JoinPayload, ClientError> {
        let ctx = Self::ctx_of(invite);
        let path = format!(
            "/v1/vaults/{}/pairings/{}",
            invite.vault_id, invite.pairing_id
        );
        let json = self
            .call_json(HttpMethod::Get, &path, b"", Some(&session.identity), false)
            .await?;
        if json["status"].as_str() != Some("joined") {
            return Err(ClientError::WrongState("pairing join has not arrived"));
        }
        let sealed_text = json["sealed"].as_str().ok_or(ClientError::BadResponse)?;
        let key = pair_key(&invite.secret, ctx)?;
        Ok(open_join(&key, ctx, &b64_decode(sealed_text)?)?)
    }

    /// Approves a polled join: seals and signs the wrap (vault key, epoch,
    /// and the approver's current head as the rollback anchor) and posts it.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn approve_pairing(
        &mut self,
        session: &mut VaultSession,
        invite: &PairingInvite,
        joiner: &JoinPayload,
        head_manifest_id: BlobId,
    ) -> Result<(), ClientError> {
        let ctx = Self::ctx_of(invite);
        let key = pair_key(&invite.secret, ctx)?;
        // The joiner gets the newest key, or the server refuses the approval.
        self.catch_up(session, "0", &[]).await?;
        let payload = WrapPayload {
            vault_key: session.vault_key.clone(),
            epoch: session.epoch,
            head_manifest_id,
            recovery_public: session.recovery_public,
        };
        let wrap = seal_wrap(
            self.rng,
            &key,
            ctx,
            &session.identity.signing,
            joiner,
            &payload,
        )?;
        let path = format!(
            "/v1/vaults/{}/pairings/{}/approve",
            invite.vault_id, invite.pairing_id
        );
        let body = serde_json::json!({ "sealed_wrap": b64_encode(&wrap), "epoch": session.epoch })
            .to_string()
            .into_bytes();
        self.call(
            HttpMethod::Post,
            &path,
            &body,
            Some(&session.identity),
            false,
        )
        .await?;
        let entry = approved_roster_entry(joiner).added_at(self.clock.now_ms());
        if !session
            .roster
            .iter()
            .any(|r| r.fingerprint == entry.fingerprint)
        {
            session.roster.push(entry);
        }
        self.save_roster(session.vault_id, &session.roster).await?;
        Ok(())
    }

    /// Starts manual pairing as the approver: runs the PAKE responder side
    /// over the (already generated) code, uploads the hello, and returns it
    /// for display beside the code. The returned state finishes the PAKE
    /// once the joiner's initiator message arrives.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn start_manual_approver(
        &mut self,
        session: &VaultSession,
        pairing_id: PairingId,
        head_manifest_id: BlobId,
        code: &str,
    ) -> Result<(ApproverHello, ManualApprover), ClientError> {
        let ctx = PairContext {
            vault_id: session.vault_id,
            pairing_id,
        };
        let normalized = normalize_manual_code(code);
        let (state, message) = Spake2Pake::start_responder(self.rng, &normalized, ctx)?;
        let hello = ApproverHello {
            approver_ed_public: session.identity.ed_pub(),
            approver_x25519_public: session.identity.x_pub(),
            head_manifest_id,
            pake_message: message,
        };
        let path = format!(
            "/v1/vaults/{}/pairings/{pairing_id}/hello",
            session.vault_id
        );
        let body = serde_json::json!({ "hello": b64_encode(&hello.encode()) })
            .to_string()
            .into_bytes();
        self.call(
            HttpMethod::Post,
            &path,
            &body,
            Some(&session.identity),
            false,
        )
        .await?;
        Ok((hello, ManualApprover { state, ctx }))
    }

    /// The approver polls the session for the joiner's PAKE initiator message.
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the initiator message lands,
    /// [`ClientError::Ended`] once the new device stopped; other variants as
    /// [`Client::prepare_vault`].
    pub async fn poll_manual_msg_a(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
    ) -> Result<Vec<u8>, ClientError> {
        let path = format!("/v1/vaults/{}/pairings/{}", ctx.vault_id, ctx.pairing_id);
        let json = self
            .call_json(HttpMethod::Get, &path, b"", Some(&session.identity), false)
            .await?;
        if let Some(why) = invite_end(&json) {
            return Err(ClientError::Ended(why));
        }
        match json["pake_msg_a"].as_str() {
            Some(text) => Ok(b64_decode(text)?),
            None => Err(ClientError::WrongState("no PAKE initiator message yet")),
        }
    }

    /// The approver opens the manual join message sealed under the early
    /// (PAKE-derived) pair key.
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the manual join lands,
    /// [`ClientError::Ended`] once the new device stopped,
    /// [`ClientError::Crypto`] when it was sealed with other digits; other
    /// variants as [`Client::prepare_vault`].
    pub async fn poll_manual_join(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
        pake_key: &[u8; 32],
    ) -> Result<JoinPayload, ClientError> {
        let path = format!("/v1/vaults/{}/pairings/{}", ctx.vault_id, ctx.pairing_id);
        let json = self
            .call_json(HttpMethod::Get, &path, b"", Some(&session.identity), false)
            .await?;
        if let Some(why) = invite_end(&json) {
            return Err(ClientError::Ended(why));
        }
        if json["status"].as_str() != Some("joined") {
            return Err(ClientError::WrongState("manual join has not arrived"));
        }
        let sealed_text = json["sealed"].as_str().ok_or(ClientError::BadResponse)?;
        let early = pair_key(pake_key, ctx)?;
        Ok(open_join(&early, ctx, &b64_decode(sealed_text)?)?)
    }

    /// Approves a manual join: seals the wrap under the transcript key and posts it.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn approve_manual(
        &mut self,
        session: &mut VaultSession,
        ctx: PairContext,
        pake_key: &[u8; 32],
        joiner: &JoinPayload,
        head_manifest_id: BlobId,
    ) -> Result<(), ClientError> {
        // The joiner gets the newest key, or the server refuses the approval.
        self.catch_up(session, "0", &[]).await?;
        let payload = WrapPayload {
            vault_key: session.vault_key.clone(),
            epoch: session.epoch,
            head_manifest_id,
            recovery_public: session.recovery_public,
        };
        let wrap = seal_wrap_manual(
            self.rng,
            pake_key,
            ctx,
            &session.identity.signing,
            &session.identity.x_secret,
            joiner,
            &payload,
        )?;
        let path = format!(
            "/v1/vaults/{}/pairings/{}/approve",
            ctx.vault_id, ctx.pairing_id
        );
        let body = serde_json::json!({ "sealed_wrap": b64_encode(&wrap), "epoch": session.epoch })
            .to_string()
            .into_bytes();
        self.call(
            HttpMethod::Post,
            &path,
            &body,
            Some(&session.identity),
            false,
        )
        .await?;
        let entry = approved_roster_entry(joiner).added_at(self.clock.now_ms());
        if !session
            .roster
            .iter()
            .any(|r| r.fingerprint == entry.fingerprint)
        {
            session.roster.push(entry);
        }
        self.save_roster(session.vault_id, &session.roster).await?;
        Ok(())
    }

    /// Ends an invite from the adding side because what the new device sent
    /// does not open: the digits typed there did not match.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure or a server refusal, as from a
    /// server without the route, where the invite runs out by itself.
    pub async fn end_wrong_digits(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
    ) -> Result<(), ClientError> {
        self.end_invite(session, ctx, "digits").await
    }

    /// Ends an invite from the adding side because the person did not add the
    /// new device. No key was sent, and none can be after this.
    ///
    /// # Errors
    /// As [`Client::end_wrong_digits`].
    pub async fn refuse_invite(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
    ) -> Result<(), ClientError> {
        self.end_invite(session, ctx, "refused").await
    }

    async fn end_invite(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
        reason: &str,
    ) -> Result<(), ClientError> {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/end",
            ctx.vault_id, ctx.pairing_id
        );
        let body = serde_json::json!({ "reason": reason })
            .to_string()
            .into_bytes();
        self.call(
            HttpMethod::Post,
            &path,
            &body,
            Some(&session.identity),
            false,
        )
        .await?;
        Ok(())
    }

    /// Ends an invite from the new device's side.
    ///
    /// # Errors
    /// As [`Client::end_wrong_digits`].
    pub async fn leave_invite(&mut self, progress: &ManualJoinProgress) -> Result<(), ClientError> {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join/end",
            progress.ctx.vault_id, progress.ctx.pairing_id
        );
        let body = serde_json::json!({ "proof": b64_encode(&progress.msg_a) })
            .to_string()
            .into_bytes();
        self.call(HttpMethod::Post, &path, &body, None, false)
            .await?;
        Ok(())
    }

    /// The joiner side of manual pairing: fetches the hello once, runs the
    /// PAKE initiator side over the typed code, posts its initiator message,
    /// then posts the join sealed under the early pair key.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no hello is stored; other variants as
    /// [`Client::prepare_vault`].
    pub async fn join_manual(
        &mut self,
        vault_id: VaultId,
        pairing_id: PairingId,
        code_typed: &str,
        identity: &DeviceIdentity,
        device_name: &str,
    ) -> Result<ManualJoinProgress, ClientError> {
        let ctx = PairContext {
            vault_id,
            pairing_id,
        };
        let hello_path = format!("/v1/vaults/{vault_id}/pairings/{pairing_id}/hello");
        let json = self
            .call_json(HttpMethod::Get, &hello_path, b"", None, false)
            .await?;
        if json["status"].as_str() != Some("ready") {
            return Err(ClientError::Pending);
        }
        let hello_text = json["hello"].as_str().ok_or(ClientError::BadResponse)?;
        let hello = ApproverHello::decode(&b64_decode(hello_text)?)?;
        let normalized = normalize_manual_code(code_typed);
        let (state_a, msg_a) = Spake2Pake::start_initiator(self.rng, &normalized, ctx)?;
        let pake_key = Spake2Pake::finish_initiator(state_a, &hello.pake_message)?;
        let join_path = format!("/v1/vaults/{vault_id}/pairings/{pairing_id}/join");
        let body = serde_json::json!({ "pake_msg_a": b64_encode(&msg_a) })
            .to_string()
            .into_bytes();
        self.call(HttpMethod::Post, &join_path, &body, None, false)
            .await?;
        let ephemeral_secret = generate_wrap_secret(self.rng)?;
        let early = pair_key(&pake_key, ctx)?;
        let payload = JoinPayload {
            ed_public: identity.ed_pub(),
            x25519_public: identity.x_pub(),
            wrap_signature: identity.wrap_signature(),
            ephemeral_public: wrap_public_bytes(&ephemeral_secret),
            device_name: device_name.to_string(),
        };
        let sealed = seal_join(self.rng, &early, ctx, &payload)?;
        let body = serde_json::json!({ "sealed": b64_encode(&sealed) })
            .to_string()
            .into_bytes();
        self.call(HttpMethod::Post, &join_path, &body, None, false)
            .await?;
        Ok(ManualJoinProgress {
            ctx,
            hello,
            ephemeral_secret,
            pake_key,
            msg_a,
            joiner_ed_public: identity.ed_pub(),
            joiner_x25519_public: identity.x_pub(),
        })
    }

    /// Collects a manual wrap and unwraps it (transcript authentication,
    /// hello head equality). `Pending` while no wrap is ready.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no wrap is ready, [`ClientError::Ended`]
    /// once the adding device ended the invite; other variants as
    /// [`Client::prepare_vault`].
    pub async fn collect_manual(
        &mut self,
        progress: &ManualJoinProgress,
        identity: &DeviceIdentity,
    ) -> Result<VaultSession, ClientError> {
        // A server from before ended invites does not read the proof.
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status?proof={}",
            progress.ctx.vault_id,
            progress.ctx.pairing_id,
            b64_encode(&progress.msg_a)
        );
        let json = self
            .call_json(HttpMethod::Get, &path, b"", None, false)
            .await?;
        if let Some(why) = invite_end(&json) {
            return Err(ClientError::Ended(why));
        }
        if json["status"].as_str() != Some("ready") {
            return Err(ClientError::Pending);
        }
        let wrap_text = json["sealed_wrap"]
            .as_str()
            .ok_or(ClientError::BadResponse)?;
        let opened = open_wrap_manual(
            &identity.x_secret,
            &progress.ephemeral_secret,
            &identity.ed_pub(),
            &identity.x_pub(),
            &progress.pake_key,
            progress.ctx,
            &progress.hello,
            &b64_decode(wrap_text)?,
        )?;
        if opened.joiner_ed_public != identity.ed_pub()
            || opened.joiner_x25519_public != identity.x_pub()
        {
            return Err(ClientError::Crypto(delu_crypt::Error::Authentication));
        }
        let approver = device_fingerprint_text(&progress.hello.approver_ed_public);
        let session = self.joined(progress.ctx.vault_id, identity, approver, opened.payload);
        self.save_device(&session, session.head_manifest_id).await?;
        self.ack_wrap(progress.ctx, identity).await;
        Ok(session)
    }
}

/// Takes apart the reply to `POST …/blobs:get` (§7.5 "Batched reads"): the
/// entries for the first of `asked`, in that order, `None` for a blob the
/// server does not have. `None` for any other reply, an empty one too, so a
/// caller that asks for the rest always gets further.
pub(crate) fn blobs_reply<'a>(reply: &'a [u8], asked: &[BlobId]) -> Option<Vec<Option<&'a [u8]>>> {
    let mut left = reply;
    let mut entries = Vec::new();
    while !left.is_empty() {
        let (id, after) = left.split_first_chunk::<16>()?;
        let (length, after) = after.split_first_chunk::<4>()?;
        if *id != asked.get(entries.len())?.as_bytes() {
            return None;
        }
        let length = u32::from_le_bytes(*length);
        if length == u32::MAX {
            entries.push(None);
            left = after;
        } else {
            let (bytes, after) = after.split_at_checked(usize::try_from(length).ok()?)?;
            entries.push(Some(bytes));
            left = after;
        }
    }
    (!entries.is_empty()).then_some(entries)
}

/// The protocol code of a refusal: the one in the server's error envelope, or
/// the one that stands for a page Cloudflare answers with itself, in front of
/// or instead of the server. Such a page has no envelope, only its error
/// number (`error code: 1027`, or the same number in the HTML form). `None`
/// for any other answer.
///
/// ```
/// use delu_sync::client::refusal_code;
/// let page = b"error code: 1027";
/// assert_eq!(refusal_code(429, page).as_deref(), Some("daily_limit"));
/// ```
#[must_use]
pub fn refusal_code(status: u16, body: &[u8]) -> Option<String> {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) {
        return value["error"]["code"].as_str().map(str::to_owned);
    }
    let page = String::from_utf8_lossy(body);
    let numbered = |number: &str| {
        ["error code: ", "Error ", "cf-error-code\">"]
            .iter()
            .any(|before| page.contains(&format!("{before}{number}")))
    };
    let code = if numbered("1027") {
        "daily_limit"
    } else if numbered("1102") {
        "server_limit"
    } else if status == 429 {
        "rate_limited"
    } else {
        return None;
    };
    Some(code.to_owned())
}

#[cfg(test)]
mod tests {
    use delu_ports::PortFuture;
    use proptest::prelude::*;

    use super::*;

    fn id(n: u8) -> BlobId {
        BlobId::from_bytes([n; 16])
    }

    fn entry(n: u8, bytes: Option<&[u8]>) -> Vec<u8> {
        let length = bytes.map_or(u32::MAX, |b| u32::try_from(b.len()).unwrap());
        [
            &[n; 16][..],
            &length.to_le_bytes(),
            bytes.unwrap_or_default(),
        ]
        .concat()
    }

    #[test]
    fn a_batched_reply_is_the_start_of_what_was_asked() {
        let asked = [id(1), id(2)];
        let one = entry(1, Some(b"ab"));
        let two = entry(2, None);
        assert_eq!(
            blobs_reply(&[one.clone(), two.clone()].concat(), &asked),
            Some(vec![Some(&b"ab"[..]), None])
        );
        assert_eq!(blobs_reply(&one, &asked), Some(vec![Some(&b"ab"[..])]));
        for bad in [
            Vec::new(),
            two.clone(),
            [one.clone(), one.clone()].concat(),
            [one.clone(), two.clone(), entry(3, None)].concat(),
            one[..one.len() - 1].to_vec(),
            one[..19].to_vec(),
        ] {
            assert_eq!(blobs_reply(&bad, &asked), None, "{bad:?}");
        }
    }

    /// Answers every request with one page, as Cloudflare's edge does, naming
    /// the server version it is given.
    #[derive(Clone, Copy)]
    struct Page(u16, &'static str, Option<&'static str>);

    impl HttpClient for Page {
        fn send(&self, _: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            let response = HttpResponse {
                status: self.0,
                headers: self
                    .2
                    .map(|version| ("x-delu-sync-version".to_owned(), version.to_owned()))
                    .into_iter()
                    .collect(),
                body: self.1.as_bytes().to_vec(),
            };
            Box::pin(async move { Ok(response) })
        }
    }

    struct Still;

    impl Clock for Still {
        fn now_ms(&self) -> i64 {
            0
        }
    }

    /// What the client makes of one call answered with `page`.
    fn asked(page: Page) -> Result<HttpResponse, ClientError> {
        let secrets = delu_ports::MemorySecretStore::new();
        let mut rng = delu_ports::SequenceRandomSource::repeated(1);
        let config = ClientConfig {
            server_origin: "https://sync.example".into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        };
        let mut client =
            Client::try_new(&page, &secrets, &Still, config, &mut rng).expect("valid origin");
        futures::executor::block_on(client.call(HttpMethod::Get, "/v1/creation", b"", None, false))
    }

    #[test]
    fn a_limit_page_is_a_refusal_the_app_knows() {
        for (status, page, code) in [
            (429, "error code: 1027", Some("daily_limit")),
            (
                429,
                "<title>Error 1027</title><p>Worker exceeded free tier limit</p>",
                Some("daily_limit"),
            ),
            (503, "error code: 1102", Some("server_limit")),
            (
                503,
                "<span class=\"cf-error-code\">1102</span>",
                Some("server_limit"),
            ),
            (429, "error code: 1015", Some("rate_limited")),
            (500, "error code: 1101", None),
            (502, "<h1>Bad gateway</h1>", None),
            // The address of a deleted Worker.
            (404, "<h1>There is nothing here yet</h1>", None),
        ] {
            let told = match asked(Page(status, page, None)) {
                Err(ClientError::Rejected { code, .. }) => Some(code),
                Err(ClientError::NoServer) => None,
                other => panic!("{other:?}"),
            };
            assert_eq!(told.as_deref(), code, "{status} {page}");
        }
    }

    #[test]
    fn an_older_server_is_refused_and_an_equal_or_newer_one_is_used() {
        let equal = MIN_SERVER_VERSION.to_string().leak();
        let newer = (MIN_SERVER_VERSION + 1).to_string().leak();
        for older in [None, Some("0"), Some("soon")] {
            let told = asked(Page(204, "", older));
            assert!(matches!(told, Err(ClientError::OldServer)), "{older:?}");
        }
        for version in [equal, newer] {
            let told = asked(Page(204, "", Some(version)));
            assert_eq!(told.map(|answer| answer.status).ok(), Some(204));
        }
        // A refusal stays what it says, from a server of any age.
        let refused = asked(Page(429, "error code: 1027", None));
        assert!(matches!(refused, Err(ClientError::Rejected { .. })));
    }

    /// A page from the network answers 200 too, and is no older server.
    #[test]
    fn a_page_from_the_network_is_not_an_older_server() {
        for page in ["<html>Sign in to Hotel Wi-Fi</html>", "OK", "[1]", "  "] {
            let told = asked(Page(200, page, None));
            assert!(matches!(told, Err(ClientError::NoServer)), "{page:?}");
        }
        for older in ["", r#"{"seq":3}"#] {
            let told = asked(Page(200, older, None));
            assert!(matches!(told, Err(ClientError::OldServer)), "{older:?}");
        }
    }

    #[test]
    fn delete_list_and_cancel_take_only_an_answer_that_names_the_version() {
        let secrets = delu_ports::MemorySecretStore::new();
        let mut rng = delu_ports::SequenceRandomSource::repeated(1);
        let identity = DeviceIdentity::generate(&mut rng).expect("identity");
        let vault = VaultId::from_bytes([1; 16]);
        let config = ClientConfig {
            server_origin: "https://sync.example".into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        };
        let list = r#"{"devices":[{"fingerprint":"abc","name":"Phone"}],"purge_after_ms":1}"#;
        for (page, used) in [
            (Page(200, list, None), false),
            (Page(200, "<html></html>", None), false),
            (Page(200, list, Some("1")), true),
        ] {
            let mut client = Client::try_new(&page, &secrets, &Still, config.clone(), &mut rng)
                .expect("valid origin");
            let listed = futures::executor::block_on(client.list_devices(&identity, vault));
            let deleted = futures::executor::block_on(client.delete_vault(&identity, vault));
            let cancelled = futures::executor::block_on(client.cancel_delete(&identity, vault));
            assert_eq!(
                (listed.is_ok(), deleted.is_ok(), cancelled.is_ok()),
                (used, used, used),
                "{}",
                page.1
            );
            if let Ok(devices) = listed {
                assert_eq!(
                    devices,
                    [ListedDevice {
                        fingerprint: "abc".into(),
                        name: "Phone".into(),
                    }]
                );
            }
        }
    }

    proptest! {
        #[test]
        fn any_page_is_read_without_a_fault(
            status in 300u16..600,
            body in prop::collection::vec(any::<u8>(), 0..200),
        ) {
            let code = refusal_code(status, &body);
            let envelope = serde_json::from_slice::<serde_json::Value>(&body).is_ok();
            prop_assert!(envelope || status != 429 || code.is_some());
        }

        #[test]
        fn a_batched_reply_of_any_bytes_answers_at_most_what_was_asked(
            reply in prop::collection::vec(any::<u8>(), 0..200),
            start in prop::bool::ANY,
        ) {
            let asked = [id(1), id(2), id(3)];
            let reply = if start { [entry(1, None), reply].concat() } else { reply };
            if let Some(entries) = blobs_reply(&reply, &asked) {
                prop_assert!(!entries.is_empty() && entries.len() <= asked.len());
            }
        }
    }
}
