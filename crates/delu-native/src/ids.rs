//! [`UlidGen`]: ULIDs made from the system time and OS entropy.

use std::sync::atomic::{AtomicU64, Ordering};

use delu_ports::{Clock, IdGen, ulid};

use crate::clock::SystemClock;
use crate::error::Error;

/// Counts the IDs made while the OS refuses entropy. See [`UlidGen::new_id`].
static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(0);

/// An [`IdGen`] that makes ULIDs: 26-character IDs that sort by creation time.
///
/// The time part comes from [`SystemClock`]; the 80 random bits come from the OS.
///
/// ```
/// use delu_native::UlidGen;
/// use delu_ports::IdGen;
/// let id = UlidGen::new().new_id();
/// assert_eq!(id.len(), 26);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct UlidGen;

impl UlidGen {
    /// A generator. It holds no state, so every generator behaves the same.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// A new ULID, or an error if the OS cannot supply random bytes.
    ///
    /// ```
    /// use delu_native::UlidGen;
    /// let id = UlidGen::new().try_new_id()?;
    /// assert_eq!(id.len(), 26);
    /// # Ok::<(), delu_native::Error>(())
    /// ```
    ///
    /// # Errors
    /// [`Error::Entropy`] if `getrandom` fails.
    pub fn try_new_id(&self) -> Result<String, Error> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(Error::Entropy)?;
        Ok(ulid(now_ms(), u128::from_le_bytes(bytes)))
    }
}

impl IdGen for UlidGen {
    /// Never fails. If the OS refuses entropy (practically never), the random bits come from
    /// the process id and a counter instead, so IDs stay unique within the run.
    fn new_id(&self) -> String {
        self.try_new_id().unwrap_or_else(|_| {
            let counter = FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed);
            fallback_id(now_ms(), counter)
        })
    }
}

/// The current time in ms, as `ulid` takes it. A clock before 1970 reads as 0.
fn now_ms() -> u64 {
    u64::try_from(SystemClock.now_ms()).unwrap_or(0)
}

/// The ID used when entropy is unavailable: the process id and a counter fill the random bits.
fn fallback_id(time_ms: u64, counter: u64) -> String {
    let entropy = (u128::from(std::process::id()) << 64) | u128::from(counter);
    ulid(time_ms, entropy)
}

#[cfg(test)]
mod tests {
    use delu_ports::IdGen;

    use super::{UlidGen, fallback_id};

    const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

    /// The millisecond time in the first ten characters of a ULID.
    fn decode_time(id: &str) -> u64 {
        let value = id.chars().fold(0u128, |acc, c| {
            let digit = CROCKFORD.find(c).and_then(|i| u128::try_from(i).ok());
            acc * 32 + digit.unwrap_or(0)
        });
        u64::try_from(value >> 80).unwrap_or(0)
    }

    #[test]
    fn fallback_ids_differ_within_a_run() {
        let a = fallback_id(1_700_000_000_000, 1);
        let b = fallback_id(1_700_000_000_000, 2);
        assert_ne!(a, b);
        assert_eq!(a.len(), 26);
        assert_eq!(decode_time(&a), 1_700_000_000_000);
    }

    #[test]
    fn try_new_id_is_a_ulid_with_the_current_time() {
        let id = UlidGen::new().try_new_id().expect("OS entropy");
        assert_eq!(id.len(), 26);
        assert!(decode_time(&id) > 1_577_836_800_000);
    }

    #[test]
    fn new_id_is_never_empty() {
        assert_eq!(UlidGen.new_id().len(), 26);
    }
}
