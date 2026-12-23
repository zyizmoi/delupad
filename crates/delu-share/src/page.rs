//! The page: what is locked, how it is cut into pieces and how a reader puts it together.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use delu_crypt::{BlobId, Kind, open, seal, share_piece_id};
use delu_ports::RandomSource;
use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::link::{LinkId, ReadingKey};
use crate::wire::{LINK_BYTES, MANIFEST_BYTES};

/// The manifest format this build writes and reads.
const FORMAT: u8 = 1;
/// A picture is cut into pieces of at most this much before locking.
pub const PIECE_PLAINTEXT: usize = 1024 * 1024;
/// The key epoch of share envelopes: a link has one key for its whole life.
const EPOCH: u16 = 1;
/// The manifest's id. A piece cannot take it: piece ids are keyed hashes.
const MANIFEST_ID: [u8; 16] = [0; 16];
/// What a page may show. Anything else in a manifest is refused.
const PICTURE_TYPES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/bmp",
    "image/svg+xml",
];

/// A shared note: an HTML document that names its pictures as [`picture_ref`], and the pictures.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    /// The document, shown in a frame where no script runs.
    pub html: String,
    /// The pictures, in the order the document counts them.
    pub pictures: Vec<Picture>,
}

/// One picture as it may leave the device.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its media type, such as `image/jpeg`.
    pub mime: String,
    /// The file.
    pub bytes: Vec<u8>,
}

impl core::fmt::Debug for Picture {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.mime, self.bytes.len())
    }
}

/// How the document names picture `n`, inside `src="…"` or `url('…')`. Note text cannot forge
/// it there, because its quotes are escaped.
#[must_use]
pub fn picture_ref(n: usize) -> String {
    format!("delu:{n}")
}

/// The locked form of a [`Page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// The locked manifest: the document and the list of pieces.
    pub manifest: Vec<u8>,
    /// The locked pieces of the pictures, each once.
    pub pieces: Vec<(BlobId, Vec<u8>)>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    v: u8,
    /// The note first. A list, so that linked notes can follow without a new format.
    pages: Vec<ManifestPage>,
    pictures: Vec<ManifestPicture>,
}

#[derive(Serialize, Deserialize)]
struct ManifestPage {
    html: String,
}

#[derive(Serialize, Deserialize)]
struct ManifestPicture {
    mime: String,
    parts: Vec<String>,
}

/// Locks `page` for one link. A picture that did not change keeps its piece ids.
///
/// # Errors
/// [`Error::TooLarge`] over the size of a piece or a link, [`Error::Random`] or a cryptographic
/// failure.
pub fn seal_page<R: RandomSource>(
    rng: &mut R,
    key: &ReadingKey,
    link: LinkId,
    page: &Page,
) -> Result<Sealed, Error> {
    let mut pieces = BTreeMap::new();
    let mut pictures = Vec::with_capacity(page.pictures.len());
    let mut total = 0usize;
    for picture in &page.pictures {
        let mut parts = Vec::new();
        for chunk in picture.bytes.chunks(PIECE_PLAINTEXT) {
            let id = share_piece_id(key.bytes(), chunk)?;
            parts.push(id.to_string());
            if let std::collections::btree_map::Entry::Vacant(slot) = pieces.entry(id) {
                let sealed = seal(
                    rng,
                    key.bytes(),
                    Kind::ShareData,
                    EPOCH,
                    link.bound_id(),
                    id,
                    chunk,
                )?;
                total += sealed.len();
                if total > LINK_BYTES {
                    return Err(Error::TooLarge);
                }
                slot.insert(sealed);
            }
        }
        pictures.push(ManifestPicture {
            mime: picture.mime.clone(),
            parts,
        });
    }
    let manifest = Manifest {
        v: FORMAT,
        pages: vec![ManifestPage {
            html: page.html.clone(),
        }],
        pictures,
    };
    let text = serde_json::to_vec(&manifest).map_err(|_| Error::Unreadable)?;
    if text.len() > MANIFEST_BYTES {
        return Err(Error::TooLarge);
    }
    let manifest = seal(
        rng,
        key.bytes(),
        Kind::ShareManifest,
        EPOCH,
        link.bound_id(),
        BlobId::from_bytes(MANIFEST_ID),
        &text,
    )?;
    if manifest.len() > MANIFEST_BYTES || total + manifest.len() > LINK_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(Sealed {
        manifest,
        pieces: pieces.into_iter().collect(),
    })
}

/// A reader opening one version of a link: the manifest first, then each piece it names.
pub struct Opening {
    key: ReadingKey,
    link: LinkId,
    manifest: Manifest,
    pieces: BTreeMap<BlobId, Vec<u8>>,
}

impl Opening {
    /// Opens the manifest.
    ///
    /// # Errors
    /// [`Error::Unreadable`] for a wrong key, altered bytes or a format this build does not know.
    pub fn new(key: &ReadingKey, link: LinkId, manifest: &[u8]) -> Result<Self, Error> {
        let opened = open(
            key.bytes(),
            Kind::ShareManifest,
            link.bound_id(),
            BlobId::from_bytes(MANIFEST_ID),
            manifest,
        )
        .map_err(|_| Error::Unreadable)?;
        let manifest: Manifest =
            serde_json::from_slice(&opened.plaintext).map_err(|_| Error::Unreadable)?;
        let known = manifest.v == FORMAT
            && manifest.pictures.iter().all(|p| {
                PICTURE_TYPES.contains(&p.mime.as_str())
                    && p.parts.iter().all(|id| id.parse::<BlobId>().is_ok())
            });
        if !known {
            return Err(Error::Unreadable);
        }
        Ok(Self {
            key: key.clone(),
            link,
            manifest,
            pieces: BTreeMap::new(),
        })
    }

    /// The pieces still to be fetched, each once.
    #[must_use]
    pub fn needed(&self) -> Vec<BlobId> {
        let mut ids: Vec<BlobId> = self
            .manifest
            .pictures
            .iter()
            .flat_map(|p| &p.parts)
            .filter_map(|id| id.parse().ok())
            .filter(|id| !self.pieces.contains_key(id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Takes one fetched piece.
    ///
    /// # Errors
    /// [`Error::Unreadable`] if it does not open as that piece of this link.
    pub fn add(&mut self, id: BlobId, sealed: &[u8]) -> Result<(), Error> {
        let opened = open(
            self.key.bytes(),
            Kind::ShareData,
            self.link.bound_id(),
            id,
            sealed,
        )
        .map_err(|_| Error::Unreadable)?;
        self.pieces.insert(id, opened.plaintext.to_vec());
        Ok(())
    }

    /// The finished document, pictures inside it.
    ///
    /// # Errors
    /// [`Error::Missing`] while a piece is still needed.
    pub fn page(&self) -> Result<String, Error> {
        let mut uris = Vec::with_capacity(self.manifest.pictures.len());
        for picture in &self.manifest.pictures {
            let mut bytes = Vec::new();
            for id in &picture.parts {
                let id: BlobId = id.parse().map_err(|_| Error::Unreadable)?;
                bytes.extend_from_slice(self.pieces.get(&id).ok_or(Error::Missing)?);
            }
            uris.push(format!(
                "data:{};base64,{}",
                picture.mime,
                STANDARD.encode(bytes)
            ));
        }
        let note = self.manifest.pages.first().ok_or(Error::Unreadable)?;
        Ok(fill_pictures(&note.html, &uris))
    }
}

/// `html` with each `src="delu:N"` and `url('delu:N')` replaced, in one pass.
fn fill_pictures(html: &str, uris: &[String]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("delu:") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let after = &from["delu:".len()..];
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, tail) = after.split_at(digits);
        let quoted = (before.ends_with("src=\"") && tail.starts_with('"'))
            || (before.ends_with("url('") && tail.starts_with('\''));
        match number.parse::<usize>().ok().and_then(|n| uris.get(n)) {
            Some(uri) if quoted => {
                out.push_str(uri);
                rest = tail;
            }
            _ => {
                out.push_str("delu:");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;
    use proptest::prelude::*;

    fn rng() -> SequenceRandomSource {
        SequenceRandomSource::new((0..=250).collect())
    }

    fn link_and_key() -> (LinkId, ReadingKey) {
        let mut rng = rng();
        (
            LinkId::random(&mut rng).unwrap(),
            ReadingKey::random(&mut rng).unwrap(),
        )
    }

    fn picture(bytes: Vec<u8>) -> Picture {
        Picture {
            mime: "image/png".into(),
            bytes,
        }
    }

    fn opened(key: &ReadingKey, link: LinkId, sealed: &Sealed) -> Result<String, Error> {
        let mut opening = Opening::new(key, link, &sealed.manifest)?;
        for (id, bytes) in &sealed.pieces {
            opening.add(*id, bytes)?;
        }
        opening.page()
    }

    #[test]
    fn a_big_picture_is_cut_and_the_same_one_is_kept_once() {
        let (link, key) = link_and_key();
        let big: Vec<u8> = (0..PIECE_PLAINTEXT * 2 + 5)
            .map(|i| u8::try_from((i % 251) ^ (i / PIECE_PLAINTEXT)).unwrap())
            .collect();
        let page = Page {
            html: "<img src=\"delu:0\"><img src=\"delu:1\">".into(),
            pictures: vec![picture(big.clone()), picture(big.clone())],
        };
        let sealed = seal_page(&mut rng(), &key, link, &page).unwrap();
        assert_eq!(sealed.pieces.len(), 3);
        let uri = format!("data:image/png;base64,{}", STANDARD.encode(&big));
        assert_eq!(
            opened(&key, link, &sealed).unwrap(),
            format!("<img src=\"{uri}\"><img src=\"{uri}\">")
        );
        // The same content keeps the same ids, under this key only.
        let again = seal_page(&mut rng(), &key, link, &page).unwrap();
        let ids = |s: &Sealed| s.pieces.iter().map(|p| p.0).collect::<Vec<_>>();
        assert_eq!(ids(&again), ids(&sealed));
        let other = ReadingKey::random(&mut SequenceRandomSource::repeated(200)).unwrap();
        assert_ne!(
            ids(&seal_page(&mut rng(), &other, link, &page).unwrap()),
            ids(&sealed)
        );
    }

    #[test]
    fn nothing_opens_with_another_key_link_or_piece() {
        let (link, key) = link_and_key();
        let page = Page {
            html: "<img src=\"delu:0\">".into(),
            pictures: vec![picture(vec![1; 10])],
        };
        let sealed = seal_page(&mut rng(), &key, link, &page).unwrap();
        let other_key = ReadingKey::random(&mut SequenceRandomSource::repeated(200)).unwrap();
        let other_link = LinkId::random(&mut SequenceRandomSource::repeated(77)).unwrap();
        assert_eq!(opened(&other_key, link, &sealed), Err(Error::Unreadable));
        assert_eq!(opened(&key, other_link, &sealed), Err(Error::Unreadable));
        let mut opening = Opening::new(&key, link, &sealed.manifest).unwrap();
        assert_eq!(opening.page(), Err(Error::Missing));
        assert_eq!(
            opening.add(BlobId::from_bytes([9; 16]), &sealed.pieces[0].1),
            Err(Error::Unreadable)
        );
        // The manifest is not a piece.
        assert_eq!(
            opening.add(sealed.pieces[0].0, &sealed.manifest),
            Err(Error::Unreadable)
        );
    }

    #[test]
    fn a_link_over_its_size_is_refused() {
        let (link, key) = link_and_key();
        let page = Page {
            html: "x".repeat(MANIFEST_BYTES),
            pictures: Vec::new(),
        };
        assert_eq!(
            seal_page(&mut rng(), &key, link, &page),
            Err(Error::TooLarge)
        );
        let pictures = (0..21u8)
            .map(|n| picture(vec![n; PIECE_PLAINTEXT]))
            .collect();
        let page = Page {
            html: String::new(),
            pictures,
        };
        assert_eq!(
            seal_page(&mut rng(), &key, link, &page),
            Err(Error::TooLarge)
        );
    }

    #[test]
    fn only_a_quoted_picture_name_is_replaced() {
        let uris = vec!["DATA".to_string()];
        assert_eq!(
            fill_pictures(
                "delu:0 <img src=\"delu:0\"> url('delu:0') src=\"delu:7\" src=&quot;delu:0&quot; delu:",
                &uris
            ),
            "delu:0 <img src=\"DATA\"> url('DATA') src=\"delu:7\" src=&quot;delu:0&quot; delu:"
        );
    }

    proptest! {
        #[test]
        fn what_is_locked_is_what_is_read(
            html in "\\PC{0,200}",
            pictures in prop::collection::vec(prop::collection::vec(any::<u8>(), 1..2000), 0..4),
        ) {
            let (link, key) = link_and_key();
            let page = Page { html, pictures: pictures.into_iter().map(picture).collect() };
            let sealed = seal_page(&mut rng(), &key, link, &page).unwrap();
            let uris: Vec<String> = page
                .pictures
                .iter()
                .map(|p| format!("data:image/png;base64,{}", STANDARD.encode(&p.bytes)))
                .collect();
            prop_assert_eq!(opened(&key, link, &sealed).unwrap(), fill_pictures(&page.html, &uris));
        }

        #[test]
        fn filling_never_panics(html in "\\PC{0,200}(delu:[0-9]{0,30}[\"']?){0,3}") {
            let _ = fill_pictures(&html, &["x".to_string()]);
            // with no picture to put in, not a byte is lost
            prop_assert_eq!(fill_pictures(&html, &[]), html);
        }
    }
}
