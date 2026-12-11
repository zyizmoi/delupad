//! [`OsRandomSource`]: the native [`RandomSource`] adapter, filled from the OS RNG.

use delu_ports::{PortError, RandomSource};

/// A [`RandomSource`] over the operating system's entropy source (`getrandom`).
///
/// ```
/// use delu_native::OsRandomSource;
/// use delu_ports::RandomSource;
///
/// let mut out = [0u8; 16];
/// OsRandomSource.fill(&mut out)?;
/// # Ok::<(), delu_ports::PortError>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct OsRandomSource;

impl RandomSource for OsRandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
        getrandom::fill(dest).map_err(|e| PortError::Io(format!("os entropy: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_without_error() {
        let mut out = [0u8; 64];
        OsRandomSource.fill(&mut out).expect("fill");
        // Two fills of a real OS source differ; a stuck all-zero fill fails.
        let mut again = [0u8; 64];
        OsRandomSource.fill(&mut again).expect("fill again");
        assert_ne!(out, again);
    }

    #[test]
    fn empty_fill_is_ok() {
        let mut out = [0u8; 0];
        assert_eq!(OsRandomSource.fill(&mut out), Ok(()));
    }
}
