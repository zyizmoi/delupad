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
//! `delu-sync/<vault>/ed25519-seed` and `…/x25519-secret` (this device's
//! keys — on the web the slice-6 `WebCrypto` adapter replaces this layer),
//! and `…/vault-key`: the vault key self-wrapped to the device X25519 key
//! (versioned ECIES, `"delu-sync-vault-wrap-v1"`), zeroized after unwrap.
//! The recovery key is never stored: `create_vault` returns it once for the
//! person to keep.

use std::collections::BTreeMap;

use base64::Engine as _;
use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use delu_crypt::{
    ApproverHello, BlobId, JoinPayload, Kind, ManualPake, PairContext, PairingId, RecoveryKey,
    Spake2Pake, Spake2Responder, VaultId, VaultKey, WrapPayload, canonical_request,
    device_fingerprint, device_fingerprint_text, generate_manual_code, generate_pairing_secret,
    generate_signing_key, generate_wrap_secret, nonce_text, normalize_manual_code, open_join,
    open_slot, open_wrap, open_wrap_manual, pair_key, seal, seal_join, seal_wrap, seal_wrap_manual,
    sign_enrolment, sign_request, signing_public_bytes, wrap_public_bytes, x25519_shared,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, RandomSource, SecretStore,
    SecretValue,
};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::manifest::{ManifestEntry, ManifestError, SnapshotManifest};
use crate::qr::{PairingInvite, QrError};

/// Why a ceremony failed. Server error codes pass through in `Rejected` so
/// the UI can show the server's sentence for the codes it knows.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ClientError {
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
    /// The server answered outside the protocol (bad JSON, wrong shape).
    #[error("unexpected server response")]
    BadResponse,
    /// The other side has not answered yet; poll again later.
    #[error("pairing is still waiting")]
    Pending,
    /// The session is not in the state this step needs.
    #[error("unexpected session state: {0}")]
    WrongState(&'static str),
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
    /// A copy of this identity from its seed bytes (same-crate use).
    pub(crate) fn cloned(&self) -> Self {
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
        secrets: &dyn SecretStore,
        rng: &mut dyn RandomSource,
        vault_id: VaultId,
    ) -> Result<Self, ClientError> {
        if let Some(stored) = secrets.get(&secret_key(vault_id, "identity")).await? {
            let text = stored.expose();
            let (ed_text, x_text) = text.split_once('.').ok_or(ClientError::BadResponse)?;
            return Ok(Self::from_seeds(
                &*decode32_zeroizing(ed_text)?,
                &*decode32_zeroizing(x_text)?,
            ));
        }
        let identity = Self::generate(rng)?;
        identity.save_seeds(secrets, vault_id).await?;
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
        secrets: &dyn SecretStore,
        vault_id: VaultId,
    ) -> Result<(), ClientError> {
        let joined = format!(
            "{}.{}",
            b64_encode(&self.signing.to_bytes()),
            b64_encode(&self.x_secret.to_bytes())
        );
        secrets
            .set(&secret_key(vault_id, "identity"), SecretValue::new(joined))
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
        extra: serde_json::Map::new(),
    }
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
            .finish()
    }
}

/// A prepared vault creation: the session plus the recovery key shown to
/// the person exactly once, before any network call has happened. The app
/// shows the key, gets confirmation it was kept, then calls
/// [`Client::commit_create`]. The recovery key is never stored by Delu Sync.
pub struct PreparedVault {
    /// The creator session (identity and vault key already stored locally).
    pub session: VaultSession,
    /// The generated recovery key, shown once and never stored by Delu Sync.
    pub recovery_key: RecoveryKey,
    /// Snapshot blob id chosen at prepare time: commit retries reuse it
    /// (verification N2), so a repeat commit cannot publish a second root.
    pub snapshot_blob_id: delu_crypt::BlobId,
    /// The sealed creation snapshot, sealed once at prepare time and
    /// resent byte-for-byte by every commit attempt.
    pub snapshot_sealed: Vec<u8>,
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

fn b64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn b64_decode(text: &str) -> Result<Vec<u8>, ClientError> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| ClientError::BadResponse)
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

const VAULT_WRAP_LABEL: &[u8] = b"delu-sync-vault-wrap-v1";
const VAULT_WRAP_VERSION: u8 = 1;
const VAULT_WRAP_LEN: usize = 1 + 32 + 24 + 34 + 16;

fn hkdf32(ikm: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, ClientError> {
    let hk = Hkdf::<Sha256>::new(None, ikm);
    let mut out = Zeroizing::new([0u8; 32]);
    hk.expand(info, &mut *out)
        .map_err(|_| ClientError::BadResponse)?;
    Ok(out)
}

/// Self-wraps `vault_key` to this device's X25519 key for `SecretStore`
/// storage: `version | eph_pub | nonce | ct(epoch_be || VK)`, subkey
/// `HKDF(shared, label || vault)`, AAD `label || vault || eph_pub`.
fn wrap_vault_key_self(
    rng: &mut dyn RandomSource,
    vault_id: VaultId,
    epoch: u16,
    vault_key: &VaultKey,
    x_pub: &[u8; 32],
) -> Result<Vec<u8>, ClientError> {
    let ephemeral = generate_wrap_secret(&mut Fwd(rng))?;
    let shared = x25519_shared(&ephemeral, x_pub)?;
    let mut info = Vec::with_capacity(VAULT_WRAP_LABEL.len() + 16);
    info.extend_from_slice(VAULT_WRAP_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let key = hkdf32(&shared[..], &info)?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| ClientError::BadResponse)?;
    let eph_pub = wrap_public_bytes(&ephemeral);
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let mut aad = Vec::with_capacity(VAULT_WRAP_LABEL.len() + 16 + 32);
    aad.extend_from_slice(VAULT_WRAP_LABEL);
    aad.extend_from_slice(&vault_id.as_bytes());
    aad.extend_from_slice(&eph_pub);
    let mut payload = Zeroizing::new(Vec::with_capacity(34));
    payload.extend_from_slice(&epoch.to_be_bytes());
    payload.extend_from_slice(vault_key.as_bytes().as_slice());
    let ciphertext = cipher
        .encrypt(
            &chacha20poly1305::XNonce::try_from(&nonce[..])
                .map_err(|_| ClientError::BadResponse)?,
            Payload {
                msg: &payload,
                aad: &aad,
            },
        )
        .map_err(|_| ClientError::Crypto(delu_crypt::Error::Authentication))?;
    let mut out = Vec::with_capacity(VAULT_WRAP_LEN);
    out.push(VAULT_WRAP_VERSION);
    out.extend_from_slice(&eph_pub);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn unwrap_vault_key_self(
    x_secret: &StaticSecret,
    vault_id: VaultId,
    wrapped: &[u8],
) -> Result<(u16, VaultKey), ClientError> {
    if wrapped.len() < VAULT_WRAP_LEN {
        return Err(delu_crypt::Error::TooShort.into());
    }
    if wrapped.len() > VAULT_WRAP_LEN {
        return Err(delu_crypt::Error::LengthOutOfRange.into());
    }
    if wrapped.first().copied() != Some(VAULT_WRAP_VERSION) {
        return Err(
            delu_crypt::Error::UnknownVersion(wrapped.first().copied().unwrap_or(0)).into(),
        );
    }
    let mut eph_pub = [0u8; 32];
    eph_pub.copy_from_slice(wrapped.get(1..33).ok_or(ClientError::BadResponse)?);
    let shared = x25519_shared(x_secret, &eph_pub)?;
    let mut info = Vec::with_capacity(VAULT_WRAP_LABEL.len() + 16);
    info.extend_from_slice(VAULT_WRAP_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let key = hkdf32(&shared[..], &info)?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| ClientError::BadResponse)?;
    let mut aad = Vec::with_capacity(VAULT_WRAP_LABEL.len() + 16 + 32);
    aad.extend_from_slice(VAULT_WRAP_LABEL);
    aad.extend_from_slice(&vault_id.as_bytes());
    aad.extend_from_slice(&eph_pub);
    let nonce = wrapped.get(33..57).ok_or(ClientError::BadResponse)?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &chacha20poly1305::XNonce::try_from(nonce).map_err(|_| ClientError::BadResponse)?,
                Payload {
                    msg: wrapped.get(57..).ok_or(ClientError::BadResponse)?,
                    aad: &aad,
                },
            )
            .map_err(|_| ClientError::Crypto(delu_crypt::Error::Authentication))?,
    );
    let mut epoch_bytes = [0u8; 2];
    epoch_bytes.copy_from_slice(plaintext.get(..2).ok_or(ClientError::BadResponse)?);
    let mut vk = Zeroizing::new([0u8; 32]);
    vk.copy_from_slice(plaintext.get(2..).ok_or(ClientError::BadResponse)?);
    Ok((
        u16::from_be_bytes(epoch_bytes),
        VaultKey::from_zeroizing(vk),
    ))
}

/// The ceremony client: one device's view of one server, over ports. The
/// RNG is generic (not a trait object) because `delu-crypt`'s generators
/// are generic over `R: RandomSource`; concrete adapters pass directly.
pub struct Client<'a, R: RandomSource> {
    http: &'a dyn HttpClient,
    secrets: &'a dyn SecretStore,
    clock: &'a dyn Clock,
    config: ClientConfig,
    rng: &'a mut R,
}

impl<'a, R: RandomSource> Client<'a, R> {
    /// Builds a client over the given ports and configuration, validating
    /// the server origin (`https`, or loopback `http` for local dev).
    ///
    /// # Errors
    /// [`ClientError::Qr`] when the origin is not https/loopback or carries
    /// a path/query/userinfo.
    pub fn try_new(
        http: &'a dyn HttpClient,
        secrets: &'a dyn SecretStore,
        clock: &'a dyn Clock,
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
        method: &str,
        path: &str,
        body: &[u8],
        signer: Option<&DeviceIdentity>,
        creation_secret: bool,
    ) -> Result<HttpResponse, ClientError> {
        let http_method = match method {
            "GET" => HttpMethod::Get,
            "POST" => HttpMethod::Post,
            "PUT" => HttpMethod::Put,
            "DELETE" => HttpMethod::Delete,
            _ => HttpMethod::Patch,
        };
        let mut request =
            HttpRequest::new(http_method, format!("{}{path}", self.origin())).body(body.to_vec());
        if let Some(identity) = signer {
            let mut nonce = [0u8; 16];
            self.rng.fill(&mut nonce)?;
            let now_ms = self.clock.now_ms();
            let fingerprint = device_fingerprint_text(&identity.ed_pub());
            let canonical = canonical_request(
                method,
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
            return Ok(response);
        }
        let value: serde_json::Value =
            serde_json::from_slice(&response.body).map_err(|_| ClientError::BadResponse)?;
        let code = value["error"]["code"]
            .as_str()
            .ok_or(ClientError::BadResponse)?
            .to_string();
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

    /// Signed-call entry point for the sync engine (same crate).
    pub(crate) async fn call_for_engine(
        &mut self,
        method: &str,
        path: &str,
        body: &[u8],
        signer: Option<&DeviceIdentity>,
        creation_secret: bool,
    ) -> Result<HttpResponse, ClientError> {
        self.call(method, path, body, signer, creation_secret).await
    }
    async fn call_json(
        &mut self,
        method: &str,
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

    async fn save_device(
        &mut self,
        vault_id: VaultId,
        identity: &DeviceIdentity,
        vault_key: &VaultKey,
        epoch: u16,
    ) -> Result<(), ClientError> {
        identity.save_seeds(self.secrets, vault_id).await?;
        let wrapped = wrap_vault_key_self(self.rng, vault_id, epoch, vault_key, &identity.x_pub())?;
        self.secrets
            .set(
                &secret_key(vault_id, "vault-key"),
                SecretValue::new(b64_encode(&wrapped)),
            )
            .await?;
        Ok(())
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
        let (epoch, vault_key) =
            unwrap_vault_key_self(&identity.x_secret, vault_id, &b64_decode(wrapped.expose())?)?;
        Ok(Some(VaultSession {
            vault_id,
            epoch,
            head_manifest_id: None,
            roster,
            identity,
            vault_key,
        }))
    }

    /// Discards a prepared-but-uncommitted vault's local records (N1).
    ///
    /// # Errors
    /// [`ClientError::Transport`] on storage failure.
    pub async fn discard_prepared(&mut self, vault_id: VaultId) -> Result<(), ClientError> {
        for part in ["pending", "identity", "vault-key", "roster"] {
            self.secrets.delete(&secret_key(vault_id, part)).await?;
        }
        Ok(())
    }

    /// Finishes or discards a pending vault after restart (N1): asks the
    /// server once — the slot exists only if creation committed, in which
    /// case the stored session loads; otherwise the prepared records are
    /// discarded and no session is returned.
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
        match self.call_json("GET", &slot_path, b"", None, false).await {
            Ok(_) => {
                self.secrets
                    .delete(&secret_key(vault_id, "pending"))
                    .await?;
                self.load_session(vault_id).await
            }
            Err(ClientError::Rejected { status: 404, .. }) => {
                self.discard_prepared(vault_id).await?;
                Ok(None)
            }
            Err(e) => Err(e),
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
        // Pending marker first (verification N1): until commit clears it,
        // load_session reports no session for this vault.
        self.secrets
            .set(&secret_key(vault_id, "pending"), SecretValue::new("1"))
            .await?;
        self.save_device(vault_id, &identity, &vault_key, 1).await?;
        let session = VaultSession {
            vault_id,
            epoch: 1,
            head_manifest_id: None,
            roster: vec![own_roster_entry(&identity, &self.config.device_name)],
            identity,
            vault_key,
        };
        self.save_roster(vault_id, &session.roster).await?;
        let snapshot = SnapshotManifest {
            v: crate::manifest::MANIFEST_VERSION,
            key_epoch: 1,
            at: self.clock.now_ms(),
            device: device_fingerprint_text(&session.identity.ed_pub()),
            device_name: self.config.device_name.clone(),
            parents: Vec::new(),
            files: BTreeMap::new(),
            roster: session.roster.clone(),
            extra: serde_json::Map::new(),
        };
        let snapshot_blob_id = BlobId::generate(self.rng)?;
        let snapshot_sealed = delu_crypt::seal(
            self.rng,
            session.vault_key.as_bytes(),
            Kind::SnapshotManifest,
            1,
            vault_id,
            snapshot_blob_id,
            &snapshot.encode(),
        )?;
        Ok(PreparedVault {
            session,
            recovery_key,
            snapshot_blob_id,
            snapshot_sealed,
        })
    }

    /// Step two of creating a vault: posts the vault (treating a
    /// `409 vault_exists` for this device's own signed request as already
    /// created, so a lost response resumes cleanly) and publishes the first
    /// roster snapshot. Repeatable after any later failure: the snapshot
    /// publish is a separate step the caller can retry on its own via
    /// [`Client::publish_roster_snapshot`].
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn commit_create(
        &mut self,
        prepared: &mut PreparedVault,
    ) -> Result<BlobId, ClientError> {
        let identity = &prepared.session.identity;
        let vault_id = prepared.session.vault_id;
        let (slot, enrol_pub) = delu_crypt::seal_slot_with_enrol_pub(
            self.rng,
            vault_id,
            1,
            &prepared.recovery_key,
            &prepared.session.vault_key,
        )?;
        let body = serde_json::json!({
            "vault_id": vault_id.to_string(),
            "ed_pub": b64_encode(&identity.ed_pub()),
            "x25519_pub": b64_encode(&identity.x_pub()),
            "slot": b64_encode(&slot),
            "enrol_pub": b64_encode(&enrol_pub),
        })
        .to_string()
        .into_bytes();
        match self
            .call("POST", "/v1/vaults", &body, Some(identity), true)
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
            "PUT",
            &snapshot_path,
            &prepared.snapshot_sealed,
            Some(identity),
            false,
        )
        .await?;
        self.secrets
            .delete(&secret_key(vault_id, "pending"))
            .await?;
        prepared.session.head_manifest_id = Some(prepared.snapshot_blob_id);
        Ok(prepared.snapshot_blob_id)
    }

    /// Recovers into a vault with no enrolled device left: fetches the slot,
    /// unwraps the vault key with the recovery key the person enters (a
    /// wrong key fails here, before any enrolment), answers the server
    /// challenge with the enrolment signature, and enrols this device.
    /// Does not publish a manifest; the caller syncs/pulls first (slice 4).
    ///
    /// # Errors
    /// [`ClientError::Crypto`] ([`delu_crypt::Error::Authentication`]) when the
    /// recovery key is wrong; other variants as [`Client::prepare_vault`].
    pub async fn recover(
        &mut self,
        vault_id: VaultId,
        recovery_key: &RecoveryKey,
    ) -> Result<VaultSession, ClientError> {
        let identity = DeviceIdentity::load_or_create(self.secrets, self.rng, vault_id).await?;
        let slot_path = format!("/v1/vaults/{vault_id}/slot");
        let slot_json = self.call_json("GET", &slot_path, b"", None, false).await?;
        let slot_text = slot_json["slot"].as_str().ok_or(ClientError::BadResponse)?;
        let slot = b64_decode(slot_text)?;
        let (epoch, vault_key, wrapping) = open_slot(vault_id, recovery_key, &slot)?;
        let challenge_path = format!("/v1/vaults/{vault_id}/recovery-challenge");
        let challenge_json = self
            .call_json("GET", &challenge_path, b"", None, false)
            .await?;
        let challenge_text = challenge_json["challenge"]
            .as_str()
            .ok_or(ClientError::BadResponse)?;
        let expires_at_ms = challenge_json["expires_at_ms"]
            .as_i64()
            .ok_or(ClientError::BadResponse)?;
        let challenge_bytes = b64_decode(challenge_text)?;
        let mut challenge = [0u8; 32];
        if challenge_bytes.len() != 32 {
            return Err(ClientError::BadResponse);
        }
        challenge.copy_from_slice(&challenge_bytes);
        let signature = sign_enrolment(
            &wrapping,
            vault_id,
            &challenge,
            &identity.ed_pub(),
            &identity.x_pub(),
        )?;
        let recovery_path = format!("/v1/vaults/{vault_id}/devices/recovery");
        let body = serde_json::json!({
            "ed_pub": b64_encode(&identity.ed_pub()),
            "x25519_pub": b64_encode(&identity.x_pub()),
            "signature": b64_encode(&signature),
            "expires_at_ms": expires_at_ms,
            "scope": "admin",
        })
        .to_string()
        .into_bytes();
        // A lost enrolment response strands a retry at 409 device_exists
        // (review I3): the server answers that only after verifying this
        // device's enrolment signature, so for this key it means enrolled —
        // finish by storing the vault key.
        match self.call("POST", &recovery_path, &body, None, false).await {
            Ok(_) => {}
            Err(ClientError::Rejected {
                status: 409, code, ..
            }) if code == "device_exists" => {}
            Err(e) => return Err(e),
        }
        self.save_device(vault_id, &identity, &vault_key, epoch)
            .await?;
        Ok(VaultSession {
            vault_id,
            epoch,
            head_manifest_id: None,
            roster: vec![own_roster_entry(&identity, &self.config.device_name)],
            identity,
            vault_key,
        })
    }
    /// Publishes a snapshot manifest naming `files` and this session's
    /// locally verified roster (review I4: never the server's device list,
    /// which a hostile server could extend). This device's own entry is
    /// upserted from its identity and configured name; other entries are
    /// what the session collected from verified wraps and manifests.
    /// Returns the manifest blob id.
    ///
    /// # Errors
    /// [`ClientError`] on transport failure, a server refusal, or a malformed response.
    pub async fn publish_roster_snapshot(
        &mut self,
        session: &VaultSession,
        files: &BTreeMap<String, ManifestEntry>,
    ) -> Result<BlobId, ClientError> {
        if files.is_empty() {
            return Err(ClientError::WrongState(
                "only the engine writes snapshots after creation; pass the folded files",
            ));
        }
        let mut roster = session.roster.clone();
        let own = own_roster_entry(&session.identity, &self.config.device_name);
        match roster.iter_mut().find(|r| r.fingerprint == own.fingerprint) {
            Some(existing) => *existing = own,
            None => roster.push(own),
        }
        let manifest = SnapshotManifest {
            v: crate::manifest::MANIFEST_VERSION,
            key_epoch: session.epoch,
            at: self.clock.now_ms(),
            device: device_fingerprint_text(&session.identity.ed_pub()),
            device_name: self.config.device_name.clone(),
            parents: session
                .head_manifest_id
                .map_or_else(Vec::new, |h| vec![h.to_string()]),
            files: files.clone(),
            roster,
            extra: serde_json::Map::new(),
        };
        let blob_id = BlobId::generate(self.rng)?;
        let envelope = seal(
            self.rng,
            session.vault_key.as_bytes(),
            Kind::SnapshotManifest,
            session.epoch,
            session.vault_id,
            blob_id,
            &manifest.encode(),
        )?;
        let path = format!("/v1/vaults/{}/blobs/{blob_id}", session.vault_id);
        self.call("PUT", &path, &envelope, Some(&session.identity), false)
            .await?;
        Ok(blob_id)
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
            .call_json("POST", &path, b"{}", Some(&session.identity), false)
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
        self.call("POST", &path, &body, None, false).await?;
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

    /// Best-effort acknowledgement that the collected wrap is consumed:
    /// failures are ignored because the wrap already opened successfully
    /// and expires on the server within its approved lifetime regardless.
    async fn ack_wrap(&mut self, ctx: PairContext) {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status/ack",
            ctx.vault_id, ctx.pairing_id
        );
        let _ = self.call("POST", &path, b"", None, false).await;
    }

    /// Collects the wrap once and unwraps it, verifying the joiner keys in
    /// the signed prefix are this device's. `Pending` while no wrap is ready.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no wrap is ready; other variants as
    /// [`Client::create_vault`].
    pub async fn collect_pairing(
        &mut self,
        progress: &JoinProgress,
        identity: &DeviceIdentity,
    ) -> Result<VaultSession, ClientError> {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status",
            progress.ctx.vault_id, progress.ctx.pairing_id
        );
        let json = self.call_json("GET", &path, b"", None, false).await?;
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
        self.save_device(
            progress.ctx.vault_id,
            identity,
            &opened.payload.vault_key,
            opened.payload.epoch,
        )
        .await?;
        self.ack_wrap(progress.ctx).await;
        Ok(VaultSession {
            vault_id: progress.ctx.vault_id,
            epoch: opened.payload.epoch,
            head_manifest_id: Some(opened.payload.head_manifest_id),
            roster: vec![own_roster_entry(identity, &self.config.device_name)],
            identity: DeviceIdentity {
                signing: ed25519_dalek::SigningKey::from_bytes(&identity.signing.to_bytes()),
                x_secret: StaticSecret::from(identity.x_secret.to_bytes()),
            },
            vault_key: opened.payload.vault_key,
        })
    }

    /// The approver polls a session and opens the join message. Returns the
    /// join payload for the approval sheet; nothing is enrolled until
    /// [`Client::approve_pairing`].
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the join lands; other variants as
    /// [`Client::create_vault`].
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
            .call_json("GET", &path, b"", Some(&session.identity), false)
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
        let payload = WrapPayload {
            vault_key: session.vault_key.clone(),
            epoch: session.epoch,
            head_manifest_id,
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
        let body = serde_json::json!({ "sealed_wrap": b64_encode(&wrap) })
            .to_string()
            .into_bytes();
        self.call("POST", &path, &body, Some(&session.identity), false)
            .await?;
        let entry = approved_roster_entry(joiner);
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
        self.call("POST", &path, &body, Some(&session.identity), false)
            .await?;
        Ok((hello, ManualApprover { state, ctx }))
    }

    /// The approver polls the session for the joiner's PAKE initiator message.
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the initiator message lands; other
    /// variants as [`Client::create_vault`].
    pub async fn poll_manual_msg_a(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
    ) -> Result<Vec<u8>, ClientError> {
        let path = format!("/v1/vaults/{}/pairings/{}", ctx.vault_id, ctx.pairing_id);
        let json = self
            .call_json("GET", &path, b"", Some(&session.identity), false)
            .await?;
        match json["pake_msg_a"].as_str() {
            Some(text) => Ok(b64_decode(text)?),
            None => Err(ClientError::WrongState("no PAKE initiator message yet")),
        }
    }

    /// The approver opens the manual join message sealed under the early
    /// (PAKE-derived) pair key.
    ///
    /// # Errors
    /// [`ClientError::WrongState`] before the manual join lands; other
    /// variants as [`Client::create_vault`].
    pub async fn poll_manual_join(
        &mut self,
        session: &VaultSession,
        ctx: PairContext,
        pake_key: &[u8; 32],
    ) -> Result<JoinPayload, ClientError> {
        let path = format!("/v1/vaults/{}/pairings/{}", ctx.vault_id, ctx.pairing_id);
        let json = self
            .call_json("GET", &path, b"", Some(&session.identity), false)
            .await?;
        if json["status"].as_str() != Some("joined") {
            return Err(ClientError::WrongState("manual join has not arrived"));
        }
        let sealed_text = json["sealed"].as_str().ok_or(ClientError::BadResponse)?;
        let early = pair_key(pake_key, ctx)?;
        Ok(open_join(&early, ctx, &b64_decode(sealed_text)?)?)
    }

    /// Approves a manual join: seals the wrap under the transcript key and posts it.
    #[allow(clippy::too_many_arguments)]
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
        let payload = WrapPayload {
            vault_key: session.vault_key.clone(),
            epoch: session.epoch,
            head_manifest_id,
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
        let body = serde_json::json!({ "sealed_wrap": b64_encode(&wrap) })
            .to_string()
            .into_bytes();
        self.call("POST", &path, &body, Some(&session.identity), false)
            .await?;
        let entry = approved_roster_entry(joiner);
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

    /// The joiner side of manual pairing: fetches the hello once, runs the
    /// PAKE initiator side over the typed code, posts its initiator message,
    /// then posts the join sealed under the early pair key.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no hello is stored; other variants as
    /// [`Client::create_vault`].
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
        let json = self.call_json("GET", &hello_path, b"", None, false).await?;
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
        self.call("POST", &join_path, &body, None, false).await?;
        let ephemeral_secret = generate_wrap_secret(self.rng)?;
        let early = pair_key(&pake_key, ctx)?;
        let payload = JoinPayload {
            ed_public: identity.ed_pub(),
            x25519_public: identity.x_pub(),
            ephemeral_public: wrap_public_bytes(&ephemeral_secret),
            device_name: device_name.to_string(),
        };
        let sealed = seal_join(self.rng, &early, ctx, &payload)?;
        let body = serde_json::json!({ "sealed": b64_encode(&sealed) })
            .to_string()
            .into_bytes();
        self.call("POST", &join_path, &body, None, false).await?;
        Ok(ManualJoinProgress {
            ctx,
            hello,
            ephemeral_secret,
            pake_key,
            joiner_ed_public: identity.ed_pub(),
            joiner_x25519_public: identity.x_pub(),
        })
    }

    /// Collects a manual wrap and unwraps it (transcript authentication,
    /// hello head equality). `Pending` while no wrap is ready.
    ///
    /// # Errors
    /// [`ClientError::Pending`] while no wrap is ready; other variants as
    /// [`Client::create_vault`].
    pub async fn collect_manual(
        &mut self,
        progress: &ManualJoinProgress,
        identity: &DeviceIdentity,
    ) -> Result<VaultSession, ClientError> {
        let path = format!(
            "/v1/vaults/{}/pairings/{}/join-status",
            progress.ctx.vault_id, progress.ctx.pairing_id
        );
        let json = self.call_json("GET", &path, b"", None, false).await?;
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
        self.save_device(
            progress.ctx.vault_id,
            identity,
            &opened.payload.vault_key,
            opened.payload.epoch,
        )
        .await?;
        self.ack_wrap(progress.ctx).await;
        Ok(VaultSession {
            vault_id: progress.ctx.vault_id,
            epoch: opened.payload.epoch,
            head_manifest_id: Some(opened.payload.head_manifest_id),
            roster: vec![own_roster_entry(identity, &self.config.device_name)],
            identity: DeviceIdentity {
                signing: ed25519_dalek::SigningKey::from_bytes(&identity.signing.to_bytes()),
                x_secret: StaticSecret::from(identity.x_secret.to_bytes()),
            },
            vault_key: opened.payload.vault_key,
        })
    }
}

/// Generates a manual-entry code for display beside the approver hello.
/// Re-exported here so ceremony callers need one import.
///
/// # Errors
/// [`ClientError::Crypto`] if the entropy source fails or keeps rejecting.
pub fn new_manual_code<R: RandomSource>(rng: &mut R) -> Result<String, ClientError> {
    Ok(generate_manual_code(rng)?)
}
