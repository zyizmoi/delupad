//! Time and ID sources. Core logic never reads the clock or randomness itself.

/// Source of the current time.
pub trait Clock {
    /// Unix time in milliseconds.
    fn now_ms(&self) -> i64;
}

/// Source of fresh unique IDs (ULID-like: sortable, 26 characters, Crockford base32).
pub trait IdGen {
    /// A new unique ID.
    fn new_id(&self) -> String;
}

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Builds a ULID string from a time and caller-supplied entropy.
///
/// The low 48 bits of `time_ms` and the low 80 bits of `entropy` are used. Platform adapters
/// call this with real time and random bytes; tests call it with fixed values.
///
/// ```
/// assert_eq!(delu_ports::ulid(0, 0), "00000000000000000000000000");
/// let a = delu_ports::ulid(1_764_806_400_000, 7);
/// assert_eq!(a.len(), 26);
/// assert!(a < delu_ports::ulid(1_764_806_400_001, 0)); // sorts by time
/// ```
#[must_use]
pub fn ulid(time_ms: u64, entropy: u128) -> String {
    let time = u128::from(time_ms) & ((1 << 48) - 1);
    let value = (time << 80) | (entropy & ((1 << 80) - 1));
    (0..26)
        .rev()
        .map(|i| {
            let idx = usize::try_from((value >> (5 * i)) & 31).unwrap_or(0);
            ALPHABET.get(idx).copied().map_or('0', char::from)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::ulid;

    #[test]
    fn known_values() {
        assert_eq!(ulid(0, 1), "00000000000000000000000001");
        assert_eq!(ulid(u64::MAX, u128::MAX), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
        assert_eq!(ulid(1, 0), "00000000010000000000000000");
    }

    #[test]
    fn sorts_by_time_then_entropy() {
        assert!(ulid(5, 9) < ulid(6, 0));
        assert!(ulid(5, 1) < ulid(5, 2));
    }
}
