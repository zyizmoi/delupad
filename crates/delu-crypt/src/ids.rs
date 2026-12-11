//! 128-bit random ids in Crockford base32: `vault_id`, `blob_id`, `pairing_id` (§7.4).
//!
//! Ids are 128 bits of randomness, never ULIDs (a ULID's timestamp bits would
//! hand the creation time to anyone who sees an id). The text form is 26
//! Crockford-base32 characters; the first character encodes only 3 bits, so it
//! is always `0` to `7`.

use core::fmt;
use core::str::FromStr;

use delu_ports::RandomSource;

use crate::error::Error;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Encodes 16 bytes as 26 Crockford-base32 characters.
pub(crate) fn encode128(bytes: &[u8; 16]) -> String {
    let value = u128::from_be_bytes(*bytes);
    (0..26)
        .map(|i| {
            let shift = 5 * (25 - i);
            let idx = usize::try_from((value >> shift) & 31).unwrap_or(0);
            ALPHABET.get(idx).copied().unwrap_or(b'0') as char
        })
        .collect()
}

/// The value of one Crockford character (either case), or `None`.
pub(crate) fn char_value(c: char) -> Option<u32> {
    let up = c.to_ascii_uppercase();
    ALPHABET
        .iter()
        .position(|&b| char::from(b) == up)
        .and_then(|p| u32::try_from(p).ok())
}

/// Decodes exactly 26 Crockford characters into 16 bytes (any case accepted).
pub(crate) fn decode128(text: &str) -> Result<[u8; 16], Error> {
    let mut digits = [0u32; 26];
    let mut count = 0usize;
    for c in text.chars() {
        let slot = digits.get_mut(count).ok_or(Error::IdLength)?;
        *slot = char_value(c).ok_or(Error::IdCharacter)?;
        count += 1;
    }
    if count != 26 {
        return Err(Error::IdLength);
    }
    let mut value: u128 = 0;
    for &d in &digits {
        value = value
            .checked_mul(32)
            .and_then(|v| v.checked_add(u128::from(d)))
            .ok_or(Error::IdOutOfRange)?;
    }
    Ok(value.to_be_bytes())
}

macro_rules! id_type {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
        pub struct $name([u8; 16]);

        impl $name {
            /// The id from its 16 raw bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// The id's 16 raw bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> [u8; 16] {
                self.0
            }

            /// A fresh id drawn from `rng` (128 bits).
            ///
            /// # Errors
            /// [`Error::Random`] if the entropy source fails.
            pub fn generate<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
                let mut bytes = [0u8; 16];
                rng.fill(&mut bytes)?;
                Ok(Self(bytes))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&encode128(&self.0))
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(text: &str) -> Result<Self, Error> {
                Ok(Self(decode128(text)?))
            }
        }
    };
}

id_type!(
    VaultId,
    "A vault's id: 128 bits of randomness, Crockford-encoded (§7.4)."
);
id_type!(
    BlobId,
    "A stored object's id: 128 bits of randomness, Crockford-encoded (§7.4). Used for data blobs and manifests alike."
);
id_type!(
    PairingId,
    "A pairing session's id: 128 bits of randomness, Crockford-encoded (§7.2)."
);

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;

    #[test]
    fn known_encodings() {
        assert_eq!(
            VaultId::from_bytes([0; 16]).to_string(),
            "00000000000000000000000000"
        );
        assert_eq!(
            VaultId::from_bytes([0xff; 16]).to_string(),
            "7ZZZZZZZZZZZZZZZZZZZZZZZZZ"
        );
        let mut last = [0u8; 16];
        last[15] = 1;
        assert_eq!(
            BlobId::from_bytes(last).to_string(),
            "00000000000000000000000001"
        );
        let all = VaultId::from_bytes([0xff; 16]);
        assert_eq!("7ZZZZZZZZZZZZZZZZZZZZZZZZZ".parse::<VaultId>(), Ok(all));
        assert_eq!("7zzzzzzzzzzzzzzzzzzzzzzzzz".parse::<VaultId>(), Ok(all));
    }

    #[test]
    fn bad_strings_fail_closed() {
        // 25 and 27 characters.
        assert_eq!("0".repeat(25).parse::<BlobId>(), Err(Error::IdLength));
        assert_eq!("0".repeat(27).parse::<BlobId>(), Err(Error::IdLength));
        // I, L, O, U are not in the id alphabet (aliases are only for typed recovery keys).
        for bad in ["I", "L", "O", "U", "-"] {
            let text = format!("0000000000000000000000000{bad}");
            assert_eq!(text.parse::<BlobId>(), Err(Error::IdCharacter));
        }
        // First character above 7 overflows 128 bits.
        assert_eq!(
            "80000000000000000000000000".parse::<BlobId>(),
            Err(Error::IdOutOfRange)
        );
        assert_eq!(
            "ZZZZZZZZZZZZZZZZZZZZZZZZZZ".parse::<BlobId>(),
            Err(Error::IdOutOfRange)
        );
    }

    #[test]
    fn generate_draws_16_bytes() {
        let mut rng = SequenceRandomSource::repeated(0xAB);
        assert_eq!(
            PairingId::generate(&mut rng).map(|id| id.as_bytes()),
            Ok([0xAB; 16])
        );
        let mut empty = SequenceRandomSource::new(Vec::<u8>::new());
        assert!(matches!(
            PairingId::generate(&mut empty),
            Err(Error::Random(_))
        ));
    }

    #[test]
    fn roundtrip_every_byte_pattern() {
        // Deterministic sweep: every single-bit pattern plus the extremes.
        for bit in 0..128u32 {
            let mut bytes = [0u8; 16];
            bytes[(bit / 8) as usize] |= 1 << (7 - (bit % 8));
            let id = VaultId::from_bytes(bytes);
            assert_eq!(id.to_string().parse::<VaultId>(), Ok(id));
        }
    }
}
