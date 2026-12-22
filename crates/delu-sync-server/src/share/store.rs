//! The files of the share links.
//!
//! ```text
//! shares/publish-password      lets a sharing key in
//! shares/keys/<fingerprint>    a sharing key's public half
//! shares/links/<link>/key      the sharing key that made it, the only one that may change it
//! shares/links/<link>/current  the live version: manifest, record, piece names, expiry
//! shares/links/<link>/pieces/  sealed pieces
//! shares/stopped/<link>        a link that ended; never used again
//! ```
//!
//! A new version is one rename of `current`, so a reader never sees half of one. A stopped link
//! is marked before its files go, and every read checks the mark first, so `remove` may run
//! beside the server.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::UNIX_EPOCH;

use delu_crypt::{BlobId, b64_decode, b64_encode, device_fingerprint_text};
use delu_ports::RandomSource;
use delu_share::{LINK_BYTES, LinkId, MANIFEST_BYTES, PIECE_BYTES, Publish, RECORD_BYTES};
use serde::{Deserialize, Serialize};

use crate::disk::{create_private_dir, replace};

/// What the smallest file takes on disk. The limits count at least this for each.
const DISK_BLOCK: u64 = 4096;
/// Sharing keys a server takes.
const MAX_KEYS: usize = 32;
/// Pieces one link may name.
const MAX_PIECES: usize = 4096;
/// How long a piece no version names is kept: a send that was cut off resumes within it.
const LOOSE_PIECE_MS: i64 = 24 * 60 * 60 * 1000;

/// What the server owner can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareLimits {
    /// Bytes one link's live version may hold.
    pub link_bytes: u64,
    /// Links at once.
    pub links: usize,
    /// Bytes all links may hold.
    pub server_bytes: u64,
    /// New versions an hour for each sharing key.
    pub sends_per_hour: u64,
    /// Times a minute one visitor may open a link.
    pub reads_per_min: u64,
    /// Bytes of one link readers may download in a day.
    pub download_bytes_per_day: u64,
}

impl Default for ShareLimits {
    fn default() -> Self {
        Self {
            link_bytes: LINK_BYTES as u64,
            links: 500,
            server_bytes: 1024 * 1024 * 1024,
            sends_per_hour: 240,
            reads_per_min: 60,
            download_bytes_per_day: 1024 * 1024 * 1024,
        }
    }
}

impl ShareLimits {
    /// The defaults, with any `DELU_SHARE_*` setting `var` knows.
    ///
    /// # Errors
    /// Names a setting that is not a whole number above zero.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let number = |name: &str, default: u64, unit: u64| match var(name) {
            None => Ok(default),
            Some(text) => text
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .and_then(|n| n.checked_mul(unit))
                .ok_or_else(|| format!("invalid {name} value")),
        };
        let d = Self::default();
        let mb = 1024 * 1024;
        Ok(Self {
            link_bytes: number("DELU_SHARE_LINK_MB", d.link_bytes, mb)?,
            links: usize::try_from(number("DELU_SHARE_LINKS", d.links as u64, 1)?)
                .map_err(|_| "invalid DELU_SHARE_LINKS value")?,
            server_bytes: number("DELU_SHARE_SERVER_MB", d.server_bytes, mb)?,
            sends_per_hour: number("DELU_SHARE_SENDS_PER_HOUR", d.sends_per_hour, 1)?,
            reads_per_min: number("DELU_SHARE_READS_PER_MINUTE", d.reads_per_min, 1)?,
            download_bytes_per_day: number(
                "DELU_SHARE_DOWNLOAD_MB_PER_DAY",
                d.download_bytes_per_day,
                mb,
            )?,
        })
    }
}

/// Why a change was refused. Nothing was changed.
#[derive(Debug, thiserror::Error)]
pub enum ShareError {
    /// The link was stopped or has expired.
    #[error("this link has ended")]
    Stopped,
    /// Another sharing key made the link.
    #[error("another sharing key made this link")]
    NotYours,
    /// Another version is live.
    #[error("another version is live")]
    Conflict {
        /// The live version; 0 when there is none.
        version: u64,
    },
    /// The version names pieces the server does not have.
    #[error("pieces are missing")]
    Missing(Vec<String>),
    /// Over a link's size.
    #[error("the link is too large")]
    TooLarge,
    /// No room for another link.
    #[error("the server has no room for another link")]
    TooManyLinks,
    /// Over the server's share of the disk.
    #[error("the server has no room left")]
    ServerFull,
    /// Not a request this server understands.
    #[error("{0}")]
    Bad(&'static str),
    /// The disk failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Serialize, Deserialize)]
struct Current {
    version: u64,
    expires_at: Option<i64>,
    updated_at: i64,
    manifest: String,
    record: String,
    pieces: Vec<String>,
}

impl Current {
    fn ended(&self, now_ms: i64) -> bool {
        self.expires_at.is_some_and(|at| at <= now_ms)
    }
}

/// One link, as its owner lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    /// Which link.
    pub id: String,
    /// Its live version.
    pub version: u64,
    /// When it ends, Unix milliseconds.
    pub expires_at: Option<i64>,
    /// When the live version arrived.
    pub updated_at: i64,
    /// Bytes it takes, each file counted as at least a disk block.
    pub bytes: u64,
    /// The sharer's sealed record of it, base64url.
    pub record: String,
}

/// The `shares/` folder of one data folder.
#[derive(Debug)]
pub struct ShareStore {
    root: PathBuf,
    limits: ShareLimits,
}

impl ShareStore {
    /// Opens `data`'s share folder, making it if need be.
    ///
    /// # Errors
    /// If the folder cannot be made.
    pub fn open(data: &Path, limits: ShareLimits) -> io::Result<Self> {
        let root = data.join("shares");
        for dir in ["keys", "links", "stopped"] {
            create_private_dir(&root.join(dir))?;
        }
        Ok(Self { root, limits })
    }

    /// The limits in force.
    #[must_use]
    pub const fn limits(&self) -> ShareLimits {
        self.limits
    }

    /// Where the publish password is kept.
    #[must_use]
    pub fn password_path(&self) -> PathBuf {
        self.root.join("publish-password")
    }

    /// The publish password, made on first use.
    ///
    /// # Errors
    /// If the file cannot be read or written, or is empty.
    pub fn publish_password<R: RandomSource>(&self, rng: &mut R) -> io::Result<String> {
        let path = self.password_path();
        match fs::read_to_string(&path) {
            Ok(text) if !text.trim().is_empty() => Ok(text.trim().to_owned()),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut bytes = [0u8; 32];
                rng.fill(&mut bytes)
                    .map_err(|_| io::Error::other("no randomness"))?;
                let text = bytes.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                replace(&path, format!("{text}\n").as_bytes())?;
                Ok(text)
            }
            Err(error) => Err(error),
        }
    }

    /// Lets a sharing key in. With `only`, every other key is put out.
    ///
    /// # Errors
    /// If there are too many keys, or the disk fails.
    pub fn add_key(&self, public: &[u8; 32], only: bool) -> Result<(), ShareError> {
        let keys = self.root.join("keys");
        let name = device_fingerprint_text(public);
        if !only && !keys.join(&name).exists() && names(&keys)?.len() >= MAX_KEYS {
            return Err(ShareError::Bad("too many sharing keys"));
        }
        replace(&keys.join(&name), b64_encode(public).as_bytes())?;
        if only {
            for other in names(&keys)?.into_iter().filter(|n| *n != name) {
                fs::remove_file(keys.join(other))?;
            }
        }
        Ok(())
    }

    /// The sharing key with this fingerprint, if it was let in.
    #[must_use]
    pub fn key(&self, fingerprint: &str) -> Option<[u8; 32]> {
        // Only the base64url alphabet: the text becomes a file name.
        if fingerprint.len() != 22
            || !fingerprint
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return None;
        }
        let text = fs::read_to_string(self.root.join("keys").join(fingerprint)).ok()?;
        b64_decode(text.trim()).ok()?.try_into().ok()
    }

    fn dir(&self, link: LinkId) -> PathBuf {
        self.root.join("links").join(link.to_string())
    }

    fn mark(&self, link: LinkId) -> PathBuf {
        self.root.join("stopped").join(link.to_string())
    }

    fn current(&self, link: LinkId) -> io::Result<Option<Current>> {
        match fs::read(self.dir(link).join("current")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The live version: none for a link that is unknown, stopped or expired.
    fn live(&self, link: LinkId, now_ms: i64) -> Option<Current> {
        if self.mark(link).exists() {
            return None;
        }
        self.current(link)
            .ok()
            .flatten()
            .filter(|current| !current.ended(now_ms))
    }

    /// The sealed manifest of a live link.
    #[must_use]
    pub fn manifest(&self, link: LinkId, now_ms: i64) -> Option<Vec<u8>> {
        b64_decode(&self.live(link, now_ms)?.manifest).ok()
    }

    /// One sealed piece the live version names.
    #[must_use]
    pub fn piece(&self, link: LinkId, piece: &str, now_ms: i64) -> Option<Vec<u8>> {
        let current = self.live(link, now_ms)?;
        current.pieces.iter().find(|p| *p == piece)?;
        fs::read(self.dir(link).join("pieces").join(piece)).ok()
    }

    /// Refuses a link that has ended, marking one that just expired.
    fn still_open(&self, link: LinkId, now_ms: i64) -> Result<(), ShareError> {
        if self.mark(link).exists() {
            return Err(ShareError::Stopped);
        }
        if self.current(link)?.is_some_and(|c| c.ended(now_ms)) {
            self.stop(link)?;
            return Err(ShareError::Stopped);
        }
        Ok(())
    }

    /// Refuses a link another sharing key than `by` made. False for a link no key has yet.
    /// The publish password lets keys in, so without this it could change any link.
    fn owned(&self, link: LinkId, by: &str) -> Result<bool, ShareError> {
        match fs::read_to_string(self.dir(link).join("key")) {
            Ok(owner) if owner == by => Ok(true),
            Ok(_) => Err(ShareError::NotYours),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Makes the link `by`'s, before its first file.
    fn claim(&self, link: LinkId, by: &str) -> io::Result<()> {
        create_private_dir(&self.dir(link))?;
        replace(&self.dir(link).join("key"), by.as_bytes())
    }

    fn room_for_a_link(&self, link: LinkId) -> Result<(), ShareError> {
        if !self.dir(link).exists() && names(&self.root.join("links"))?.len() >= self.limits.links {
            return Err(ShareError::TooManyLinks);
        }
        Ok(())
    }

    /// Keeps one sealed piece until a version names it. `by` is the fingerprint of the sharing
    /// key that sent it.
    ///
    /// # Errors
    /// [`ShareError`]; nothing was kept.
    pub fn put_piece(
        &self,
        link: LinkId,
        piece: &str,
        bytes: &[u8],
        by: &str,
        now_ms: i64,
    ) -> Result<(), ShareError> {
        self.still_open(link, now_ms)?;
        let claimed = self.owned(link, by)?;
        let id = piece_name(piece)?;
        if bytes.is_empty() || bytes.len() > PIECE_BYTES {
            return Err(ShareError::TooLarge);
        }
        let pieces = self.dir(link).join("pieces");
        let path = pieces.join(id);
        // The id is a keyed hash of the content, so what is there is this.
        if path.exists() {
            return Ok(());
        }
        self.room_for_a_link(link)?;
        let size = bytes.len() as u64;
        // Room for the live version and the one on its way.
        if folder_bytes(&self.dir(link))? + size > self.limits.link_bytes.saturating_mul(2) {
            return Err(ShareError::TooLarge);
        }
        if folder_bytes(&self.root.join("links"))? + size > self.limits.server_bytes {
            return Err(ShareError::ServerFull);
        }
        if !claimed {
            self.claim(link, by)?;
        }
        create_private_dir(&pieces)?;
        replace(&path, bytes)?;
        Ok(())
    }

    /// Makes a link, or swaps it to a new version in one step, for the sharing key with the
    /// fingerprint `by`.
    ///
    /// # Errors
    /// [`ShareError`]; the live version is as it was.
    pub fn publish(
        &self,
        link: LinkId,
        next: &Publish,
        by: &str,
        now_ms: i64,
    ) -> Result<u64, ShareError> {
        self.still_open(link, now_ms)?;
        let claimed = self.owned(link, by)?;
        let manifest = b64_decode(&next.manifest)
            .ok()
            .filter(|m| !m.is_empty())
            .ok_or(ShareError::Bad("bad manifest"))?;
        let record = b64_decode(&next.record).map_err(|_| ShareError::Bad("bad record"))?;
        if manifest.len() > MANIFEST_BYTES || record.len() > RECORD_BYTES {
            return Err(ShareError::TooLarge);
        }
        if next.expires_at.is_some_and(|at| at <= now_ms) {
            return Err(ShareError::Bad("the expiry is in the past"));
        }
        if next.pieces.len() > MAX_PIECES {
            return Err(ShareError::TooLarge);
        }
        let mut named = HashSet::new();
        for piece in &next.pieces {
            named.insert(piece_name(piece)?);
        }

        let old = self.current(link)?;
        let version = old.as_ref().map_or(0, |c| c.version);
        if next.replaces != version {
            // The answer to a send can be lost; the same send again is not a conflict.
            let again = old.as_ref().is_some_and(|c| {
                next.replaces.checked_add(1) == Some(c.version)
                    && c.manifest == next.manifest
                    && c.record == next.record
                    && c.expires_at == next.expires_at
                    && c.pieces == next.pieces
            });
            return if again {
                Ok(version)
            } else {
                Err(ShareError::Conflict { version })
            };
        }

        let pieces = self.dir(link).join("pieces");
        let mut size = (manifest.len() + record.len()) as u64;
        let mut missing = Vec::new();
        for piece in &named {
            match fs::metadata(pieces.join(piece)) {
                Ok(meta) => size += meta.len(),
                Err(_) => missing.push((*piece).to_owned()),
            }
        }
        if !missing.is_empty() {
            missing.sort_unstable();
            return Err(ShareError::Missing(missing));
        }
        if size > self.limits.link_bytes {
            return Err(ShareError::TooLarge);
        }
        self.room_for_a_link(link)?;
        let added = (manifest.len() + record.len()) as u64;
        if folder_bytes(&self.root.join("links"))? + added > self.limits.server_bytes {
            return Err(ShareError::ServerFull);
        }

        let current = Current {
            version: version + 1,
            expires_at: next.expires_at,
            updated_at: now_ms,
            manifest: next.manifest.clone(),
            record: next.record.clone(),
            pieces: next.pieces.clone(),
        };
        let text = serde_json::to_vec(&current)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if !claimed {
            self.claim(link, by)?;
        }
        replace(&self.dir(link).join("current"), &text)?;
        // What only the old version used goes now. A reader caught in between asks again.
        for piece in old.iter().flat_map(|c| &c.pieces) {
            if !named.contains(piece.as_str()) {
                let _ = fs::remove_file(pieces.join(piece));
            }
        }
        Ok(current.version)
    }

    /// Ends a link for good: its files are deleted and the id is refused from now on.
    ///
    /// # Errors
    /// If the disk fails.
    pub fn stop(&self, link: LinkId) -> io::Result<()> {
        replace(&self.mark(link), b"")?;
        match fs::remove_dir_all(self.dir(link)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Whether the link was ever made here or stopped here.
    #[must_use]
    pub fn knows(&self, link: LinkId) -> bool {
        self.mark(link).exists() || self.dir(link).exists()
    }

    fn links(&self) -> io::Result<Vec<LinkId>> {
        let mut ids: Vec<LinkId> = names(&self.root.join("links"))?
            .iter()
            .filter_map(|name| LinkId::from_str(name).ok())
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// Every live link.
    ///
    /// # Errors
    /// If the disk fails.
    pub fn list(&self, now_ms: i64) -> io::Result<Vec<Listed>> {
        let mut out = Vec::new();
        for link in self.links()? {
            let Some(current) = self.live(link, now_ms) else {
                continue;
            };
            out.push(Listed {
                id: link.to_string(),
                version: current.version,
                expires_at: current.expires_at,
                updated_at: current.updated_at,
                bytes: folder_bytes(&self.dir(link))?,
                record: current.record,
            });
        }
        Ok(out)
    }

    /// Ends expired links and drops pieces no version has named for a day.
    ///
    /// # Errors
    /// If the disk fails.
    pub fn sweep(&self, now_ms: i64) -> io::Result<()> {
        for link in self.links()? {
            let current = self.current(link)?;
            if self.mark(link).exists() || current.as_ref().is_some_and(|c| c.ended(now_ms)) {
                self.stop(link)?;
                continue;
            }
            let pieces = self.dir(link).join("pieces");
            let named: HashSet<&str> = current
                .iter()
                .flat_map(|c| &c.pieces)
                .map(String::as_str)
                .collect();
            let mut left = false;
            for name in names(&pieces)? {
                let path = pieces.join(&name);
                if !named.contains(name.as_str()) && written_ms(&path)? + LOOSE_PIECE_MS < now_ms {
                    fs::remove_file(path)?;
                } else {
                    left = true;
                }
            }
            if current.is_none() && !left {
                fs::remove_dir_all(self.dir(link))?;
            }
        }
        Ok(())
    }
}

/// A piece id in its one written form, safe as a file name.
fn piece_name(piece: &str) -> Result<&str, ShareError> {
    BlobId::from_str(piece)
        .ok()
        .filter(|id| id.to_string() == piece)
        .map(|_| piece)
        .ok_or(ShareError::Bad("bad piece id"))
}

/// The names in a folder; none if there is no folder.
fn names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut out = Vec::new();
    for entry in entries {
        if let Ok(name) = entry?.file_name().into_string() {
            out.push(name);
        }
    }
    Ok(out)
}

/// The bytes the files under `dir` take, each at least a [`DISK_BLOCK`], so that many tiny
/// ones cannot fill the disk under a limit that counts their lengths.
fn folder_bytes(dir: &Path) -> io::Result<u64> {
    let mut total = 0;
    for name in names(dir)? {
        let path = dir.join(name);
        // A file can go between the listing and here.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        total += if meta.is_dir() {
            folder_bytes(&path)?
        } else {
            meta.len().max(DISK_BLOCK)
        };
    }
    Ok(total)
}

fn written_ms(path: &Path) -> io::Result<i64> {
    let at = fs::metadata(path)?.modified()?;
    Ok(at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)))
}
