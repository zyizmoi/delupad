//! Sending a note to its link: which version may replace which, and what goes up.
//!
//! A device sends only if its own copy has held what the link shows now, so a device that is
//! behind never puts older words over newer ones.

use delu_crypt::b64_encode;
use delu_ports::{Clock, HttpClient, RandomSource};
use serde::{Deserialize, Serialize};

use crate::address::ServerAddress;
use crate::client::{Auth, Client, Refusal};
use crate::error::Error;
use crate::link::{LinkId, ReadingKey, link_url};
use crate::page::{Page, Sealed, seal_page};
use crate::record::{Fingerprint, Record, SharingKey};
use crate::wire::Publish;

/// The fingerprints a device remembers of its own copy.
const HELD: usize = 32;
/// Times one send answers what the server says before it gives up until the next save.
const ROUNDS: usize = 3;

/// What a device keeps about one link it sends to. It holds no key: the reading key is inside
/// the sealed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    /// Which link.
    pub link: String,
    /// The note's id.
    pub note: String,
    /// When the link ends, Unix milliseconds; none lasts until stopped.
    pub expires_at: Option<i64>,
    /// When the version readers see was sent; none before the first.
    pub sent_at: Option<i64>,
    record: String,
    version: u64,
    shown: Option<Fingerprint>,
    #[serde(default)]
    held: Vec<Fingerprint>,
    #[serde(default)]
    pieces: Vec<String>,
}

/// A note as it was just read, whole, from this device's disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// Its title.
    pub title: String,
    /// What it was made from.
    pub built: Fingerprint,
    /// The page readers get.
    pub page: Page,
}

/// How a send ended, when nothing was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// Readers now see this version.
    Done,
    /// Readers saw it already.
    Unchanged,
    /// The link shows a version this device's copy never had: it waits for sync.
    Behind,
}

impl Shared {
    /// A new link for `note`, not yet sent.
    ///
    /// # Errors
    /// [`Error::Random`] or a cryptographic failure.
    pub fn new<R: RandomSource>(
        rng: &mut R,
        key: &SharingKey,
        note: &str,
        title: &str,
        expires_at: Option<i64>,
    ) -> Result<Self, Error> {
        let link = LinkId::random(rng)?;
        let reading = ReadingKey::random(rng)?.fragment();
        let record = key.seal_record(rng, link, &Record::new(note, title, &reading, None))?;
        Ok(Self {
            link: link.to_string(),
            note: note.to_owned(),
            expires_at,
            sent_at: None,
            record,
            version: 0,
            shown: None,
            held: Vec::new(),
            pieces: Vec::new(),
        })
    }

    /// Whether readers already see what `built` was made from: nothing to send, and no key to
    /// read for it.
    #[must_use]
    pub fn shows(&self, built: &Fingerprint) -> bool {
        self.shown.as_ref() == Some(built)
    }

    /// The address to hand out.
    ///
    /// # Errors
    /// [`Error`] when `key` is not the one that made the link.
    pub fn url(&self, server: &ServerAddress, key: &SharingKey) -> Result<String, Error> {
        let link: LinkId = self.link.parse()?;
        let record = key.open_record(link, &self.record)?;
        let reading = ReadingKey::from_fragment(&record.reading)?;
        Ok(link_url(server.as_str(), link, &reading))
    }

    /// Remembers that this device's copy of the note has been `built`.
    fn hold(&mut self, built: &Fingerprint) {
        self.held.retain(|held| held != built);
        self.held.push(built.clone());
        let over = self.held.len().saturating_sub(HELD);
        self.held.drain(..over);
    }
}

/// Sends `draft` to `shared`'s link, or finds that it must not or need not.
///
/// # Errors
/// [`Refusal`]; readers see what they saw before.
pub async fn send<H, C, R>(
    client: &Client<'_, H, C>,
    key: &SharingKey,
    rng: &mut R,
    shared: &mut Shared,
    draft: &Draft,
) -> Result<Sent, Refusal>
where
    H: HttpClient + ?Sized,
    C: Clock + ?Sized,
    R: RandomSource,
{
    shared.hold(&draft.built);
    if shared.shown.as_ref() == Some(&draft.built) {
        return Ok(Sent::Unchanged);
    }
    let link: LinkId = shared.link.parse().map_err(Refusal::Local)?;
    let reading = key.open_record(link, &shared.record)?.reading;
    let sealed = seal_page(
        rng,
        &ReadingKey::from_fragment(&reading)?,
        link,
        &draft.page,
    )?;
    let record = Record::new(
        &shared.note,
        &draft.title,
        &reading,
        Some(draft.built.clone()),
    );
    let record = key.seal_record(rng, link, &record)?;
    let names: Vec<String> = sealed.pieces.iter().map(|(id, _)| id.to_string()).collect();
    let new: Vec<String> = names
        .iter()
        .filter(|name| !shared.pieces.contains(name))
        .cloned()
        .collect();
    upload(client, key, rng, link, &sealed, &new).await?;

    let manifest = b64_encode(&sealed.manifest);
    for _ in 0..ROUNDS {
        let version = Publish {
            replaces: shared.version,
            expires_at: shared.expires_at,
            manifest: manifest.clone(),
            record: record.clone(),
            pieces: names.clone(),
        };
        match client.publish(rng, key, link, &version).await {
            Ok(version) => {
                shared.version = version;
                shared.shown = Some(draft.built.clone());
                shared.record = record;
                shared.pieces = names;
                shared.sent_at = Some(client.clock.now_ms());
                return Ok(Sent::Done);
            }
            Err(Refusal::Missing(missing)) => {
                upload(client, key, rng, link, &sealed, &missing).await?;
            }
            // The server lost the link, say to an older backup: make it anew.
            Err(Refusal::Conflict(0)) => shared.version = 0,
            Err(Refusal::Conflict(_)) => {
                let listed = client.list(rng, Auth::Key(key)).await?;
                let Some(live) = listed.into_iter().find(|l| l.id == shared.link) else {
                    return Err(Refusal::Stopped);
                };
                match key.open_record(link, &live.record)?.built {
                    // This very version arrived; only the answer was lost.
                    Some(built) if built == draft.built => {
                        shared.version = live.version;
                        shared.shown = Some(built);
                        shared.record = live.record;
                        shared.pieces = names;
                        shared.sent_at = Some(live.updated_at);
                        return Ok(Sent::Done);
                    }
                    Some(built) if shared.held.contains(&built) => {
                        shared.version = live.version;
                        shared.shown = Some(built);
                    }
                    _ => return Ok(Sent::Behind),
                }
            }
            Err(refused) => return Err(refused),
        }
    }
    Err(Refusal::Conflict(shared.version))
}

/// Uploads the pieces of `sealed` named in `which`.
async fn upload<H, C, R>(
    client: &Client<'_, H, C>,
    key: &SharingKey,
    rng: &mut R,
    link: LinkId,
    sealed: &Sealed,
    which: &[String],
) -> Result<(), Refusal>
where
    H: HttpClient + ?Sized,
    C: Clock + ?Sized,
    R: RandomSource,
{
    for (id, bytes) in &sealed.pieces {
        let name = id.to_string();
        if which.contains(&name) {
            client
                .put_piece(rng, key, link, &name, bytes.clone())
                .await?;
        }
    }
    Ok(())
}
