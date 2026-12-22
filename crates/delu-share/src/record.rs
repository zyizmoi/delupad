//! The sharing key, and the sharer's own locked note of each link.
//!
//! The server keeps one record per link and cannot read it: it is sealed with a key made from
//! the sharing key's secret, of which the server holds only the public half.

use core::fmt;

use delu_crypt::{
    BlobId, Kind, b64_decode, b64_encode, content_hash, generate_signing_key, open, seal,
    signing_public_bytes,
};
use delu_ports::RandomSource;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::Error;
use crate::link::LinkId;

/// The record's id inside a link, apart from the manifest's.
const RECORD_ID: [u8; 16] = [1; 16];
/// The key epoch: a record is sealed with its sharing key for the link's whole life.
const EPOCH: u16 = 1;
/// The record format this build writes and reads.
const FORMAT: u8 = 1;

/// Signs every change to the links it made, and opens their records. It is wiped when dropped
/// and never printed.
#[derive(Clone)]
pub struct SharingKey(SigningKey);

impl SharingKey {
    /// A new one.
    ///
    /// # Errors
    /// [`Error::Random`] if the source fails.
    pub fn random<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
        generate_signing_key(rng)
            .map(Self)
            .map_err(|_| Error::Random)
    }

    /// The key from the text the device's secret store keeps.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let bytes = Zeroizing::new(b64_decode(text).ok()?);
        let secret: Zeroizing<[u8; 32]> = Zeroizing::new(bytes.as_slice().try_into().ok()?);
        Some(Self(SigningKey::from_bytes(&secret)))
    }

    /// The text the device's secret store keeps.
    #[must_use]
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(b64_encode(Zeroizing::new(self.0.to_bytes()).as_slice()))
    }

    /// The public half, as the server keeps it.
    #[must_use]
    pub fn public(&self) -> [u8; 32] {
        signing_public_bytes(&self.0)
    }

    pub(crate) const fn signing(&self) -> &SigningKey {
        &self.0
    }

    /// Locks `record` for `link`, as the server keeps it (base64url).
    ///
    /// # Errors
    /// [`Error::Random`] or a cryptographic failure.
    pub fn seal_record<R: RandomSource>(
        &self,
        rng: &mut R,
        link: LinkId,
        record: &Record,
    ) -> Result<String, Error> {
        let text = Zeroizing::new(serde_json::to_vec(record).map_err(|_| Error::Unreadable)?);
        let secret = Zeroizing::new(self.0.to_bytes());
        let sealed = seal(
            rng,
            &secret,
            Kind::ShareManifest,
            EPOCH,
            link.bound_id(),
            BlobId::from_bytes(RECORD_ID),
            &text,
        )?;
        Ok(b64_encode(&sealed))
    }

    /// Opens the record of `link`.
    ///
    /// # Errors
    /// [`Error::Unreadable`] for another sharing key's record, altered bytes or a newer format.
    pub fn open_record(&self, link: LinkId, sealed: &str) -> Result<Record, Error> {
        let bytes = b64_decode(sealed).map_err(|_| Error::Unreadable)?;
        let secret = Zeroizing::new(self.0.to_bytes());
        let opened = open(
            &secret,
            Kind::ShareManifest,
            link.bound_id(),
            BlobId::from_bytes(RECORD_ID),
            &bytes,
        )
        .map_err(|_| Error::Unreadable)?;
        let record: Record =
            serde_json::from_slice(&opened.plaintext).map_err(|_| Error::Unreadable)?;
        (record.v == FORMAT)
            .then_some(record)
            .ok_or(Error::Unreadable)
    }
}

impl fmt::Debug for SharingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharingKey(..)")
    }
}

/// What a version of a link was made from: the title and each file, as one hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fingerprint(String);

impl Fingerprint {
    /// The fingerprint of `title`, the note file's bytes and each picture file's bytes.
    ///
    /// ```
    /// use delu_share::Fingerprint;
    ///
    /// let one = Fingerprint::of("Plan", b"# Plan\n", &[]);
    /// assert_eq!(one, Fingerprint::of("Plan", b"# Plan\n", &[]));
    /// assert_ne!(one, Fingerprint::of("Plans", b"# Plan\n", &[]));
    /// assert_ne!(one, Fingerprint::of("Plan", b"# Plan\n", &[b"png"]));
    /// ```
    #[must_use]
    pub fn of(title: &str, note: &[u8], pictures: &[&[u8]]) -> Self {
        let mut parts = String::new();
        for part in [title.as_bytes(), note]
            .into_iter()
            .chain(pictures.iter().copied())
        {
            parts.push_str(&content_hash(part).to_hex());
        }
        Self(content_hash(parts.as_bytes()).to_hex())
    }
}

/// The sharer's own note of a link.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub(crate) v: u8,
    /// The note's id, from its `delu-id:` line.
    pub note: String,
    /// Its title, as the list of links names it.
    pub title: String,
    /// What follows `#` in the link.
    pub reading: String,
    /// What the live version was made from; none before the first.
    pub built: Option<Fingerprint>,
}

impl Record {
    /// A record of `note`, opened by the fragment `reading`.
    #[must_use]
    pub fn new(note: &str, title: &str, reading: &str, built: Option<Fingerprint>) -> Self {
        Self {
            v: FORMAT,
            note: note.to_owned(),
            title: title.to_owned(),
            reading: reading.to_owned(),
            built,
        }
    }
}

impl fmt::Debug for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Neither the title nor the reading key belongs in a log.
        f.write_str("Record(..)")
    }
}
