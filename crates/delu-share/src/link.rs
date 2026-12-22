//! The link: `https://server/s/<link id>#1.<reading key>`.
//!
//! The part after `#` stays in the browser (RFC 3986 §3.5). The `1.` is the format of that part;
//! a later form, say with a password, gets another number.

use core::fmt;
use core::str::FromStr;

use delu_crypt::{VaultId, b64_decode, b64_encode};
use delu_ports::RandomSource;
use zeroize::Zeroizing;

use crate::error::Error;

/// Which link: 128 random bits as 26 Crockford base32 characters. It is also bound into every
/// locked object of the link, so nothing moved from another link opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkId(VaultId);

impl LinkId {
    /// A new one.
    ///
    /// # Errors
    /// [`Error::Random`] if the source fails.
    pub fn random<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
        let mut bytes = [0u8; 16];
        rng.fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(VaultId::from_bytes(bytes)))
    }

    pub(crate) const fn bound_id(self) -> VaultId {
        self.0
    }
}

impl fmt::Display for LinkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for LinkId {
    type Err = Error;

    /// Only the one written form, so a link has one address.
    fn from_str(text: &str) -> Result<Self, Error> {
        let id = VaultId::from_str(text).map_err(|_| Error::LinkId)?;
        (id.to_string() == text)
            .then_some(Self(id))
            .ok_or(Error::LinkId)
    }
}

/// The key that opens one link, and nothing else. It is wiped when dropped and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct ReadingKey(Zeroizing<[u8; 32]>);

impl ReadingKey {
    /// A new one.
    ///
    /// # Errors
    /// [`Error::Random`] if the source fails.
    pub fn random<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        rng.fill(bytes.as_mut_slice()).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The key from what follows `#` in a link, with or without the `#`.
    ///
    /// # Errors
    /// [`Error::Incomplete`] for anything but a whole key of a form this build knows.
    pub fn from_fragment(fragment: &str) -> Result<Self, Error> {
        let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
        let text = fragment.strip_prefix("1.").ok_or(Error::Incomplete)?;
        let decoded = Zeroizing::new(b64_decode(text).map_err(|_| Error::Incomplete)?);
        let bytes: [u8; 32] = decoded
            .as_slice()
            .try_into()
            .map_err(|_| Error::Incomplete)?;
        Ok(Self(Zeroizing::new(bytes)))
    }

    /// What goes after the `#`.
    #[must_use]
    pub fn fragment(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("1.{}", b64_encode(self.bytes())))
    }
}

impl fmt::Debug for ReadingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReadingKey(..)")
    }
}

/// The address to hand out. `server` is the server as typed, such as `https://notes.example`.
///
/// ```
/// use delu_share::{LinkId, ReadingKey, link_url};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::repeated(1);
/// let (link, key) = (LinkId::random(&mut rng)?, ReadingKey::random(&mut rng)?);
/// let url = link_url("https://notes.example/", link, &key);
/// let (address, after) = url.split_once('#').unwrap();
/// assert_eq!(address, format!("https://notes.example/s/{link}"));
/// assert_eq!(ReadingKey::from_fragment(after)?, key);
/// # Ok::<(), delu_share::Error>(())
/// ```
#[must_use]
pub fn link_url(server: &str, link: LinkId, key: &ReadingKey) -> String {
    format!(
        "{}/s/{link}#{}",
        server.trim_end_matches('/'),
        key.fragment().as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;

    #[test]
    fn a_cut_or_newer_fragment_is_incomplete() {
        let key = ReadingKey::random(&mut SequenceRandomSource::repeated(3)).unwrap();
        let whole = key.fragment();
        assert_eq!(ReadingKey::from_fragment(&whole).unwrap(), key);
        for bad in ["", "#", "1.", &whole[..whole.len() - 1], &whole[2..]] {
            assert_eq!(
                ReadingKey::from_fragment(bad),
                Err(Error::Incomplete),
                "{bad}"
            );
        }
        let newer = whole.replacen("1.", "2.", 1);
        assert_eq!(ReadingKey::from_fragment(&newer), Err(Error::Incomplete));
        assert_eq!(format!("{key:?}"), "ReadingKey(..)");
    }

    #[test]
    fn a_link_id_has_one_written_form() {
        let id = LinkId::random(&mut SequenceRandomSource::repeated(11)).unwrap();
        assert_eq!(id.to_string().parse::<LinkId>().unwrap(), id);
        let lower = id.to_string().to_lowercase();
        assert_ne!(lower, id.to_string());
        assert_eq!(lower.parse::<LinkId>(), Err(Error::LinkId));
        assert_eq!("../etc".parse::<LinkId>(), Err(Error::LinkId));
    }
}
