//! Random bytes. Core logic never draws randomness itself; platform adapters supply it.

use crate::PortError;

/// Source of unpredictable bytes, for nonces, keys and ids.
///
/// Native adapters fill from the OS RNG; the web adapter fills from `WebCrypto`.
/// Core code takes a `RandomSource` as an input, so tests can drive it with
/// fixed bytes and every format can carry a known-answer test vector.
///
/// ```
/// use delu_ports::{PortError, RandomSource};
///
/// struct Zeroes;
/// impl RandomSource for Zeroes {
///     fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
///         dest.fill(0);
///         Ok(())
///     }
/// }
///
/// let mut out = [0u8; 4];
/// Zeroes.fill(&mut out)?;
/// assert_eq!(out, [0, 0, 0, 0]);
/// # Ok::<(), PortError>(())
/// ```
pub trait RandomSource {
    /// Fills `dest` with random bytes.
    ///
    /// # Errors
    /// [`PortError`] if the platform entropy source is unavailable.
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError>;
}
