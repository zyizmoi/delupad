//! Delu Sync cryptography (§7.3 of `docs/spec/sync-protocol.md`): sealed
//! envelopes, the recovery slot, pairing seals and signed wraps, the manual
//! PAKE, request signing, the signature on every synced change, the key chain
//! for rotation, 128-bit Crockford ids
//! and manifest content hashes — one pure, wasm-clean core crate.
//!
//! Everything here is a pure function over caller-supplied bytes and keys:
//! randomness arrives through a [`RandomSource`](delu_ports::RandomSource),
//! time is never read, and there is no filesystem, thread or network in this
//! crate. Sealing draws its nonce from the caller's source inside the call
//! and takes no nonce argument (seal-once, §7.3); callers write the sealed
//! bytes ahead and resend them byte-for-byte after any failure.
//!
//! ```
//! use delu_crypt::{seal, open, Kind, VaultId, BlobId, VaultKey};
//! use delu_ports::SequenceRandomSource;
//!
//! let vault_key = VaultKey::from_bytes([7u8; 32]);
//! let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
//! let mut rng = SequenceRandomSource::repeated(9);
//! let sealed = seal(&mut rng, vault_key.as_bytes(), Kind::DataBlob, 1, vault, blob, b"# Plan\n")?;
//! // The same sealed bytes reopen identically (write-ahead, §7.3).
//! assert_eq!(open(vault_key.as_bytes(), Kind::DataBlob, vault, blob, &sealed)?.plaintext.as_slice(), b"# Plan\n");
//! # Ok::<(), delu_crypt::Error>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod change;
mod envelope;
mod error;
mod hash;
mod ids;
mod keychain;
mod keys;
mod pairing;
mod pake;
mod record;
mod signing;
mod slot;

pub use record::MAX_DEVICES;

pub use change::{
    CHANGE_LABEL, CHANGE_TRAILER_LEN, SignedChange, sign_change, split_change, verify_change,
};
pub use envelope::{
    ENVELOPE_VERSION, EnvelopeHeader, HEADER_LEN, Kind, NONCE_LEN, OpenedEnvelope, PAD_BUCKET_LEN,
    SHARE_LABEL, SYNC_LABEL, Sealer, TAG_LEN, open, parse_header, seal,
};
pub use error::Error;
pub use hash::{
    ContentHash, b64_decode, b64_encode, content_hash, hex_decode, hex_encode, sha256_hex,
    share_piece_id,
};
pub use ids::{BlobId, PairingId, VaultId};
pub use keychain::{
    KEYCHAIN_LABEL, KEYCHAIN_VERSION, KeyChainLink, ROTATION_WRAP_VERSION, VAULT_WRAP_LABEL,
    VAULT_WRAP_VERSION, adopt_rotated_key, open_key_chain_link, open_vault_key_at_epoch,
    seal_key_chain_link, unwrap_vault_key_self, wrap_vault_key, wrap_vault_key_self,
};
pub use keys::{
    ENROL_LABEL, RECOVERY_WRAP_LABEL, VaultKey, device_fingerprint, device_fingerprint_text,
    enrol_public_bytes, enrol_signing_key, generate_signing_key, generate_wrap_secret,
    parse_fingerprint_text, recover_message, recovery_wrap_secret, sign_bytes, sign_recover,
    sign_recovery_cancel, sign_recovery_delete, signing_public_bytes, verify_bytes, verify_recover,
    verify_recovery_cancel, verify_recovery_delete, wrap_public_bytes, x25519_shared,
};
pub use pairing::{
    ApproverHello, HELLO_VERSION, JOIN_VERSION, JoinPayload, MAX_DEVICE_NAME_LEN, OpenedWrap,
    PAIR_LABEL, PAIR_WRAP_LABEL, PairContext, WRAP_VERSION, WrapPayload, WrapPendingDevice,
    generate_pairing_secret, manual_pair_key, open_join, open_wrap, open_wrap_manual, pair_key,
    seal_join, seal_wrap, seal_wrap_manual, verify_wrap_signature,
};
pub use pake::{
    MANUAL_CODE_LEN, ManualPake, Spake2Initiator, Spake2Pake, Spake2Responder,
    generate_manual_code, normalize_manual_code,
};
pub use record::{
    HistoryRoot, KEY_RECORD_LABEL, KEY_RECORD_VERSION, KeyRecord, Reader, Recipient,
    WRAP_KEY_LABEL, seal_key_record, sign_wrap_key, verify_wrap_key,
};
pub use signing::{canonical_request, nonce_text, parse_nonce_text, sign_request, verify_request};
pub use slot::{
    RecoveryKey, RecoveryWrappingKey, SLOT_LABEL, SLOT_MAX_LEN, SLOT_VERSION, SealedSlot,
    SlotParams, open_slot, recovery_wrapping_key, seal_slot, seal_slot_with_public_keys,
};
