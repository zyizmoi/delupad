//! Manual pairing entry by PAKE (§7.2 step 6): the fallback when there is no
//! camera for the QR. Both devices run SPAKE2 over the short typed code; the
//! session key replaces the pairing secret for the join seal, and
//! [`crate::manual_pair_key`] then binds the transcript (both devices' public
//! keys, vault, pairing id, head manifest) into the wrap key.
//!
//! The PAKE sits behind the [`ManualPake`] trait in this one module, so the
//! implementation (today the `RustCrypto` `spake2` crate, the one
//! `magic-wormhole` uses) can be swapped for `CPace` later without touching
//! pairing. **The `spake2` crate is not formally audited**; manual entry is
//! the fallback to the QR path, whose secret needs no PAKE at all.
//! `spake2` 0.4 also has no zeroize support: its in-flight state (the code
//! bytes and secret scalar) is not wiped on drop. The derived session key
//! this module returns is `Zeroizing`; the limitation is recorded here and
//! in the spec so a future CPace swap can close it.
//!
//! Randomness comes from the caller's [`RandomSource`] only: the crate's
//! `*_with_rng` constructors are fed through a small adapter, and its
//! system-RNG constructors are never used (core code takes randomness as an
//! input). The code is used as the PAKE password exactly as supplied —
//! normalize both sides identically ([`normalize_manual_code`]) — and the
//! SPAKE2 identities are `vault_id || pairing_id` (side A, the joiner) and
//! `pairing_id || vault_id` (side B, the approver).

use std::cell::Cell;

use delu_ports::{PortError, RandomSource};
use rand_core::{CryptoRng, RngCore};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::error::Error;
use crate::pairing::PairContext;

/// A password-authenticated key exchange for manual pairing entry.
///
/// Implementations are single-session: start once, exchange one message,
/// finish once. The initiator is the joining device (side A), the responder
/// the enrolled device (side B).
pub trait ManualPake {
    /// State held between start and finish by the initiator.
    type InitiatorState;
    /// State held between start and finish by the responder.
    type ResponderState;

    /// Starts the initiator side: returns its state and the message to send.
    ///
    /// # Errors
    /// [`Error::Random`] if the entropy source fails.
    fn start_initiator<R: RandomSource>(
        rng: &mut R,
        code: &[u8],
        ctx: PairContext,
    ) -> Result<(Self::InitiatorState, Vec<u8>), Error>;

    /// Starts the responder side: returns its state and the message to send.
    ///
    /// # Errors
    /// [`Error::Random`] if the entropy source fails.
    fn start_responder<R: RandomSource>(
        rng: &mut R,
        code: &[u8],
        ctx: PairContext,
    ) -> Result<(Self::ResponderState, Vec<u8>), Error>;

    /// Finishes the initiator side from the responder's message.
    ///
    /// # Errors
    /// [`Error::BadPakeMessage`] for a malformed or wrong-side message.
    fn finish_initiator(
        state: Self::InitiatorState,
        message: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, Error>;

    /// Finishes the responder side from the initiator's message.
    ///
    /// # Errors
    /// [`Error::BadPakeMessage`] for a malformed or wrong-side message.
    fn finish_responder(
        state: Self::ResponderState,
        message: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, Error>;
}

/// Length of a generated manual-entry code, in digits (review M4).
pub const MANUAL_CODE_LEN: usize = 8;

fn check_code(code: &[u8]) -> Result<(), Error> {
    if code.len() < MANUAL_CODE_LEN {
        return Err(Error::BadPakeMessage);
    }
    Ok(())
}

/// Generates a manual-entry code: [`MANUAL_CODE_LEN`] decimal digits drawn
/// from `rng` with rejection sampling (no modulo bias). The existing device
/// shows it (grouped for reading, e.g. `1234 5678`); the joiner types it and
/// both sides [`normalize_manual_code`] and start the PAKE with it. Codes
/// below [`MANUAL_CODE_LEN`] bytes are refused by both PAKE starts.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails or keeps landing in the
/// rejection range.
pub fn generate_manual_code<R: RandomSource>(rng: &mut R) -> Result<String, Error> {
    // Largest multiple of 10^8 in u32 range: draws at or above it retry.
    const BOUND: u32 = 4_294_000_000;
    for _ in 0..1000 {
        let mut bytes = Zeroizing::new([0u8; 4]);
        rng.fill(&mut *bytes)?;
        let value = u32::from_le_bytes(*bytes);
        if value < BOUND {
            return Ok(format!("{:08}", value % 100_000_000));
        }
    }
    Err(Error::Random(delu_ports::PortError::Unsupported(
        "manual code draw kept rejecting".into(),
    )))
}

/// Normalizes a typed manual-entry code for use as the PAKE password:
/// ASCII-uppercase folding, then removes whitespace and `-`. Both devices
/// must normalize identically; the comparison the person makes is against
/// the code the existing device shows, separators and all.
///
/// ```
/// use delu_crypt::normalize_manual_code;
/// assert_eq!(normalize_manual_code(" 1234-5678\n"), b"12345678");
/// ```
#[must_use]
pub fn normalize_manual_code(code: &str) -> Vec<u8> {
    code.bytes()
        .map(|b| b.to_ascii_uppercase())
        .filter(|b| !b.is_ascii_whitespace() && *b != b'-')
        .collect()
}

/// Adapts a [`RandomSource`] to the `rand_core` 0.6 RNG SPAKE2 draws from.
/// A source failure is remembered (the first one wins) and reported by the
/// caller once the start call returns, so no failure is ever turned into
/// silently weak randomness: the fill is zeroed and the start is refused.
struct SourceRng<'a, R: RandomSource> {
    source: &'a mut R,
    failed: &'a Cell<Option<PortError>>,
}

impl<R: RandomSource> RngCore for SourceRng<'_, R> {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0u8; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0u8; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        if let Err(e) = self.source.fill(dest) {
            dest.fill(0);
            if self.failed.take().is_none() {
                self.failed.set(Some(e));
            }
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        match self.source.fill(dest) {
            Ok(()) => Ok(()),
            Err(e) => {
                dest.fill(0);
                if self.failed.take().is_none() {
                    self.failed.set(Some(e));
                }
                let code = core::num::NonZeroU32::new(rand_core::Error::CUSTOM_START)
                    .unwrap_or(core::num::NonZeroU32::MIN);
                Err(rand_core::Error::from(code))
            }
        }
    }
}

impl<R: RandomSource> CryptoRng for SourceRng<'_, R> {}

fn identities(ctx: PairContext) -> (Vec<u8>, Vec<u8>) {
    let mut a = Vec::with_capacity(32);
    a.extend_from_slice(&ctx.vault_id.as_bytes());
    a.extend_from_slice(&ctx.pairing_id.as_bytes());
    let mut b = Vec::with_capacity(32);
    b.extend_from_slice(&ctx.pairing_id.as_bytes());
    b.extend_from_slice(&ctx.vault_id.as_bytes());
    (a, b)
}

fn finish_key(result: Result<Vec<u8>, spake2::Error>) -> Result<Zeroizing<[u8; 32]>, Error> {
    let key = Zeroizing::new(result.map_err(|_| Error::BadPakeMessage)?);
    if key.len() != 32 {
        return Err(Error::BadPakeMessage);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&key);
    Ok(out)
}

/// `SPAKE2` (`RustCrypto` `spake2` crate) behind [`ManualPake`]. Not formally
/// audited — see the module docs.
pub struct Spake2Pake;

/// Initiator state for [`Spake2Pake`]: opaque, single-use, unserializable.
pub struct Spake2Initiator(Spake2<Ed25519Group>);

/// Responder state for [`Spake2Pake`]: opaque, single-use, unserializable.
pub struct Spake2Responder(Spake2<Ed25519Group>);

impl ManualPake for Spake2Pake {
    type InitiatorState = Spake2Initiator;
    type ResponderState = Spake2Responder;

    fn start_initiator<R: RandomSource>(
        rng: &mut R,
        code: &[u8],
        ctx: PairContext,
    ) -> Result<(Self::InitiatorState, Vec<u8>), Error> {
        check_code(code)?;
        let failed = Cell::new(None::<PortError>);
        let (id_a, id_b) = identities(ctx);
        let (state, message) = Spake2::<Ed25519Group>::start_a_with_rng(
            &Password::new(code),
            &Identity::new(&id_a),
            &Identity::new(&id_b),
            SourceRng {
                source: rng,
                failed: &failed,
            },
        );
        if let Some(e) = failed.into_inner() {
            return Err(Error::Random(e));
        }
        Ok((Spake2Initiator(state), message))
    }

    fn start_responder<R: RandomSource>(
        rng: &mut R,
        code: &[u8],
        ctx: PairContext,
    ) -> Result<(Self::ResponderState, Vec<u8>), Error> {
        check_code(code)?;
        let failed = Cell::new(None::<PortError>);
        let (id_a, id_b) = identities(ctx);
        let (state, message) = Spake2::<Ed25519Group>::start_b_with_rng(
            &Password::new(code),
            &Identity::new(&id_a),
            &Identity::new(&id_b),
            SourceRng {
                source: rng,
                failed: &failed,
            },
        );
        if let Some(e) = failed.into_inner() {
            return Err(Error::Random(e));
        }
        Ok((Spake2Responder(state), message))
    }

    fn finish_initiator(
        state: Self::InitiatorState,
        message: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, Error> {
        finish_key(state.0.finish(message))
    }

    fn finish_responder(
        state: Self::ResponderState,
        message: &[u8],
    ) -> Result<Zeroizing<[u8; 32]>, Error> {
        finish_key(state.0.finish(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{PairingId, VaultId};
    use delu_ports::SequenceRandomSource;

    fn ctx() -> PairContext {
        PairContext {
            vault_id: VaultId::from_bytes([1; 16]),
            pairing_id: PairingId::from_bytes([2; 16]),
        }
    }

    fn exchange(
        code_a: &[u8],
        code_b: &[u8],
    ) -> (
        Result<Zeroizing<[u8; 32]>, Error>,
        Result<Zeroizing<[u8; 32]>, Error>,
    ) {
        let mut rng_a = SequenceRandomSource::new((0u8..=255).cycle().take(128).collect());
        let mut rng_b = SequenceRandomSource::new((0..128u8).map(|i| 255 - i).collect());
        let (state_a, msg_a) =
            Spake2Pake::start_initiator(&mut rng_a, code_a, ctx()).expect("start a");
        let (state_b, msg_b) =
            Spake2Pake::start_responder(&mut rng_b, code_b, ctx()).expect("start b");
        (
            Spake2Pake::finish_initiator(state_a, &msg_b),
            Spake2Pake::finish_responder(state_b, &msg_a),
        )
    }

    #[test]
    fn same_code_same_key() {
        let (a, b) = exchange(b"12345678", b"12345678");
        assert!(a.is_ok() && a == b, "both sides must derive one key");
    }

    #[test]
    fn wrong_code_derives_a_different_key() {
        let (a, b) = exchange(b"12345678", b"12345679");
        match (a, b) {
            (Ok(ka), Ok(kb)) => assert_ne!(ka, kb),
            (Err(_), _) | (_, Err(_)) => {} // a refusal is also a correct outcome
        }
    }

    #[test]
    fn wrong_sides_and_tampered_messages_fail() {
        let mut rng_a = SequenceRandomSource::repeated(3);
        let mut rng_b = SequenceRandomSource::repeated(4);
        let (state_a, msg_a) =
            Spake2Pake::start_initiator(&mut rng_a, b"code1234", ctx()).expect("a");
        let (state_b, msg_b) =
            Spake2Pake::start_responder(&mut rng_b, b"code1234", ctx()).expect("b");
        // Feeding each side its own message (wrong side byte) is refused.
        let saved_a = state_a;
        let (state_a2, _again) =
            Spake2Pake::start_initiator(&mut SequenceRandomSource::repeated(5), b"code1234", ctx())
                .expect("a2");
        assert_eq!(
            Spake2Pake::finish_initiator(saved_a, &msg_a),
            Err(Error::BadPakeMessage)
        );
        assert_eq!(
            Spake2Pake::finish_responder(state_b, &msg_b),
            Err(Error::BadPakeMessage)
        );
        let _ = state_a2;
        // Truncated message.
        let (state_a3, _) =
            Spake2Pake::start_initiator(&mut SequenceRandomSource::repeated(6), b"code1234", ctx())
                .expect("a3");
        assert_eq!(
            Spake2Pake::finish_initiator(state_a3, &msg_b[..10]),
            Err(Error::BadPakeMessage)
        );
    }

    #[test]
    fn empty_source_is_refused_not_zero_filled() {
        let mut rng = SequenceRandomSource::new(Vec::<u8>::new());
        assert!(matches!(
            Spake2Pake::start_initiator(&mut rng, b"code1234", ctx()),
            Err(Error::Random(_))
        ));
    }

    #[test]
    fn normalize_code() {
        assert_eq!(normalize_manual_code("12 34-56\t78"), b"12345678");
        assert_eq!(normalize_manual_code(""), b"");
    }

    #[test]
    fn short_codes_are_refused_and_generated_codes_parse() {
        let mut rng = SequenceRandomSource::repeated(3);
        assert!(matches!(
            Spake2Pake::start_initiator(&mut rng, b"short", ctx()),
            Err(Error::BadPakeMessage)
        ));
        let mut rng = SequenceRandomSource::new(vec![0x2Au8, 0, 0, 0]);
        let code = generate_manual_code(&mut rng).expect("code");
        assert_eq!(code, "00000042");
        assert_eq!(normalize_manual_code("0000 0042"), code.as_bytes());
    }
}
