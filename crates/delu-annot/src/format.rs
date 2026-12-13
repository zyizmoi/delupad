//! The data format epoch of a vault's `.delu/` sidecars.
//!
//! A vault holds `.delu/format.json` with `{"epoch": 1}`. The epoch is not the app version: it
//! says whether two devices running different versions can safely share the vault. A missing file
//! means epoch 1, so every vault made before the file existed is valid.
//!
//! * A build knows the highest epoch it can **read** and the epoch it **writes** ([`Support`]).
//! * A vault above what a build reads is opened **read-only** ([`Access::ReadOnly`]) with one calm
//!   notice. Nothing is written, deleted or re-anchored.
//! * A pre-release build never advances an epoch: it writes the epoch of the latest stable.
//! * Two copies of the file merge by taking the larger epoch ([`merge_format`]).
//!
//! ```
//! use delu_annot::{Access, Channel, Support};
//!
//! let support = Support::CURRENT;
//! assert_eq!(support.access(None), Access::ReadWrite);
//! assert!(matches!(support.access(Some(r#"{"epoch": 2}"#)), Access::ReadOnly { .. }));
//! assert_eq!(Channel::of_version("0.2.0-beta.1"), Channel::Prerelease);
//! ```

// Reason: nearly every public fn here is a cheap pure function; `#[must_use]` on each adds noise.
#![allow(clippy::must_use_candidate)]

use std::fmt;

use serde::{Deserialize, Serialize};

/// Where the epoch lives, relative to the vault root.
pub const FORMAT_PATH: &str = ".delu/format.json";

/// What an older build shows when it meets a newer vault.
pub const UPDATE_NOTICE: &str =
    "This vault was updated by a newer Delupad. Update Delu to edit it.";

/// A data format epoch: a whole number, 1 or more.
///
/// ```
/// use delu_annot::Epoch;
/// assert_eq!(Epoch::FIRST.get(), 1);
/// assert!(Epoch::new(0).is_none());
/// assert!(Epoch::new(2) > Some(Epoch::FIRST));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(u32);

impl Epoch {
    /// The epoch every vault has until a file says otherwise.
    pub const FIRST: Self = Self(1);

    /// An epoch, or `None` for 0 (epochs start at 1).
    pub const fn new(n: u32) -> Option<Self> {
        if n == 0 { None } else { Some(Self(n)) }
    }

    /// The number.
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Epoch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Why `.delu/format.json` could not be understood.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FormatError {
    /// The text is not JSON of the form `{"epoch": N}`.
    #[error("format.json is not valid: {0}")]
    Invalid(String),
    /// The epoch is 0; epochs start at 1.
    #[error("format.json epoch must be 1 or more")]
    Zero,
}

#[derive(Serialize, Deserialize)]
struct Doc {
    epoch: u32,
}

/// Reads an epoch from the text of `format.json`. Other keys are ignored.
///
/// # Errors
/// [`FormatError`] when the text is not `{"epoch": N}` with N of 1 or more.
///
/// ```
/// use delu_annot::{parse_format, Epoch};
/// assert_eq!(parse_format(r#"{"epoch": 3, "note": "x"}"#)?, Epoch::new(3).unwrap());
/// assert!(parse_format("{").is_err());
/// # Ok::<(), delu_annot::FormatError>(())
/// ```
pub fn parse_format(text: &str) -> Result<Epoch, FormatError> {
    let doc: Doc = serde_json::from_str(text).map_err(|e| FormatError::Invalid(e.to_string()))?;
    Epoch::new(doc.epoch).ok_or(FormatError::Zero)
}

/// The text of a `format.json` holding `epoch`.
///
/// ```
/// use delu_annot::{format_json, Epoch};
/// assert_eq!(format_json(Epoch::FIRST), "{\"epoch\":1}\n");
/// ```
pub fn format_json(epoch: Epoch) -> String {
    // A struct of one integer always serialises.
    let mut s = serde_json::to_string(&Doc { epoch: epoch.0 }).unwrap_or_default();
    s.push('\n');
    s
}

/// Merges two copies of `format.json` by keeping the larger epoch.
///
/// # Errors
/// [`FormatError`] when either copy cannot be read; the caller keeps both files then.
///
/// ```
/// assert_eq!(delu_annot::merge_format(r#"{"epoch":1}"#, r#"{"epoch":2}"#)?, "{\"epoch\":2}\n");
/// # Ok::<(), delu_annot::FormatError>(())
/// ```
pub fn merge_format(ours: &str, theirs: &str) -> Result<String, FormatError> {
    Ok(format_json(parse_format(ours)?.max(parse_format(theirs)?)))
}

/// Which kind of build is running. It decides which epoch the build may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Channel {
    /// A release with no pre-release part (`0.1.0`).
    Stable,
    /// A beta or nightly (`0.2.0-beta.1`, `0.1.0-nightly.20261204+abc1234`).
    Prerelease,
}

impl Channel {
    /// The channel of a `SemVer` string: anything with a `-` pre-release part is a pre-release.
    pub fn of_version(version: &str) -> Self {
        let core = version.split_once('+').map_or(version, |(v, _)| v);
        if core.contains('-') {
            Self::Prerelease
        } else {
            Self::Stable
        }
    }
}

/// What a vault allows this build to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Access {
    /// Read and write as usual.
    ReadWrite,
    /// Read only: write no sidecar, delete nothing, re-anchor nothing.
    ReadOnly {
        /// The vault's epoch, or `None` when `format.json` could not be read.
        found: Option<Epoch>,
        /// The highest epoch this build reads.
        supported: Epoch,
    },
}

impl Access {
    /// True when nothing may be written.
    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly { .. })
    }

    /// The notice to show, when read-only.
    pub const fn notice(self) -> Option<&'static str> {
        if self.is_read_only() {
            Some(UPDATE_NOTICE)
        } else {
            None
        }
    }
}

/// The epochs a build knows.
///
/// Epoch N+1 arrives in two releases: the first *reads* N+1 and still *writes* N; a later one
/// writes N+1. `stable_writes` is what the latest stable release writes, and what any
/// pre-release writes too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Support {
    reads_up_to: Epoch,
    writes: Epoch,
    stable_writes: Epoch,
}

impl Support {
    /// This build's support. Raise it only in a release that finalises a format (VERSIONING.md, 6.3).
    pub const CURRENT: Self = Self {
        reads_up_to: Epoch::FIRST,
        writes: Epoch::FIRST,
        stable_writes: Epoch::FIRST,
    };

    /// A support table. `None` unless `stable_writes <= writes <= reads_up_to`: a build never
    /// writes an epoch it cannot read.
    pub fn new(reads_up_to: Epoch, writes: Epoch, stable_writes: Epoch) -> Option<Self> {
        (stable_writes <= writes && writes <= reads_up_to).then_some(Self {
            reads_up_to,
            writes,
            stable_writes,
        })
    }

    /// The highest epoch this build reads.
    pub const fn reads_up_to(&self) -> Epoch {
        self.reads_up_to
    }

    /// The epoch this build writes on `channel`. A pre-release writes the stable epoch: only a
    /// stable release may move a vault forward.
    pub const fn writes_for(&self, channel: Channel) -> Epoch {
        match channel {
            Channel::Stable => self.writes,
            Channel::Prerelease => self.stable_writes,
        }
    }

    /// What this build may do with a vault whose `format.json` holds `text` (`None` when the file
    /// is missing, which means epoch 1). A file that cannot be read is treated as newer: read-only is
    /// the safe side, and a half-synced file is read again on the next open.
    pub fn access(&self, text: Option<&str>) -> Access {
        let found = match text.map(parse_format) {
            None => Epoch::FIRST,
            Some(Ok(e)) => e,
            Some(Err(_)) => {
                return Access::ReadOnly {
                    found: None,
                    supported: self.reads_up_to,
                };
            }
        };
        if found <= self.reads_up_to {
            Access::ReadWrite
        } else {
            Access::ReadOnly {
                found: Some(found),
                supported: self.reads_up_to,
            }
        }
    }

    /// Like [`Support::access`], from the outcome of reading `format.json`: `Ok(None)` is a missing
    /// file (epoch 1), and a read that failed (`Err`) is read-only, never taken for a missing file, so
    /// a briefly unreadable file is not stamped over.
    ///
    /// ```
    /// use delu_annot::Support;
    /// let s = Support::CURRENT;
    /// assert!(!s.access_from::<()>(&Ok(None)).is_read_only());
    /// assert!(s.access_from(&Err("permission denied")).is_read_only());
    /// ```
    pub fn access_from<E>(&self, read: &Result<Option<&str>, E>) -> Access {
        match read {
            Ok(text) => self.access(*text),
            Err(_) => Access::ReadOnly {
                found: None,
                supported: self.reads_up_to,
            },
        }
    }

    /// The text to create `format.json` with, or `None` to leave it alone.
    ///
    /// It only fills in a missing file. An existing file is never rewritten here, even when it holds a
    /// lower epoch: raising a vault's epoch is a prompt to the user in a synced vault, never silent.
    pub fn stamp(&self, existing: Option<&str>, channel: Channel) -> Option<String> {
        existing
            .is_none()
            .then(|| format_json(self.writes_for(channel)))
    }

    /// The epoch a raise would move a vault at `vault_epoch` to, or `None`
    /// when no raise is due: a pre-release never advances an epoch
    /// (VERSIONING.md 6.3.5), nor does a vault already at (or past) what
    /// this build writes, nor one this build may only read.
    pub fn raise_to(&self, vault_epoch: Epoch, channel: Channel) -> Option<Epoch> {
        if channel == Channel::Prerelease {
            return None;
        }
        let target = self.writes_for(channel);
        (vault_epoch < target && vault_epoch <= self.reads_up_to).then_some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(n: u32) -> Epoch {
        Epoch::new(n).expect("nonzero")
    }

    #[test]
    fn missing_file_is_epoch_one() {
        assert_eq!(Support::CURRENT.access(None), Access::ReadWrite);
    }

    #[test]
    fn same_epoch_is_read_write() {
        assert_eq!(
            Support::CURRENT.access(Some(r#"{"epoch":1}"#)),
            Access::ReadWrite
        );
    }

    #[test]
    fn a_newer_vault_is_read_only_with_the_notice() {
        let a = Support::CURRENT.access(Some(r#"{"epoch": 2}"#));
        assert_eq!(
            a,
            Access::ReadOnly {
                found: Some(e(2)),
                supported: e(1)
            }
        );
        assert!(a.is_read_only());
        assert!(
            a.notice()
                .is_some_and(|n| n.contains("Update Delu to edit"))
        );
        assert_eq!(Access::ReadWrite.notice(), None);
    }

    #[test]
    fn a_build_that_reads_ahead_still_edits_an_epoch_it_reads() {
        let s = Support::new(e(2), e(1), e(1)).expect("valid");
        assert_eq!(s.access(Some(r#"{"epoch":2}"#)), Access::ReadWrite);
        assert!(s.access(Some(r#"{"epoch":3}"#)).is_read_only());
    }

    #[test]
    fn an_unreadable_file_is_read_only() {
        for bad in [
            "",
            "{",
            "[]",
            r#"{"epoch":"2"}"#,
            r#"{"epoch":0}"#,
            r#"{"epoch":-1}"#,
            "{}",
        ] {
            assert_eq!(
                Support::CURRENT.access(Some(bad)),
                Access::ReadOnly {
                    found: None,
                    supported: e(1)
                },
                "{bad:?}"
            );
        }
    }

    #[test]
    fn prereleases_never_advance_the_epoch() {
        // A build that finalises epoch 2: stable writes 2, a beta of it still writes the stable 1.
        let s = Support::new(e(2), e(2), e(1)).expect("valid");
        assert_eq!(s.writes_for(Channel::Stable), e(2));
        assert_eq!(s.writes_for(Channel::Prerelease), e(1));
        assert_eq!(
            s.stamp(None, Channel::Prerelease),
            Some("{\"epoch\":1}\n".into())
        );
        assert_eq!(
            s.stamp(None, Channel::Stable),
            Some("{\"epoch\":2}\n".into())
        );
    }

    #[test]
    fn stamp_never_rewrites_an_existing_file() {
        let s = Support::new(e(2), e(2), e(1)).expect("valid");
        assert_eq!(s.stamp(Some(r#"{"epoch":1}"#), Channel::Stable), None);
        assert_eq!(s.stamp(Some("garbage"), Channel::Stable), None);
    }

    #[test]
    fn support_cannot_write_what_it_cannot_read() {
        assert!(Support::new(e(1), e(2), e(1)).is_none());
        assert!(Support::new(e(2), e(1), e(2)).is_none());
    }

    #[test]
    fn channels() {
        assert_eq!(Channel::of_version("0.1.0"), Channel::Stable);
        assert_eq!(Channel::of_version("0.1.0+abc1234"), Channel::Stable);
        assert_eq!(Channel::of_version("0.2.0-beta.1"), Channel::Prerelease);
        assert_eq!(
            Channel::of_version("0.1.0-nightly.20261204+abc1234"),
            Channel::Prerelease
        );
    }

    #[test]
    fn merge_takes_the_larger_and_refuses_garbage() {
        assert_eq!(
            merge_format(r#"{"epoch":2}"#, r#"{"epoch":1}"#).as_deref(),
            Ok("{\"epoch\":2}\n")
        );
        assert_eq!(
            merge_format(r#"{"epoch":1}"#, r#"{"epoch":2}"#).as_deref(),
            Ok("{\"epoch\":2}\n")
        );
        assert!(merge_format("{", r#"{"epoch":1}"#).is_err());
    }

    #[test]
    fn json_round_trips_and_ignores_other_keys() {
        assert_eq!(parse_format(&format_json(e(7))), Ok(e(7)));
        assert_eq!(parse_format(r#"{"epoch":4,"min_app":"0.4.0"}"#), Ok(e(4)));
    }

    #[test]
    fn raise_to_only_on_stable_behind_reads_up_to() {
        let s = Support::new(e(2), e(2), e(1)).expect("table");
        assert_eq!(s.raise_to(e(1), Channel::Stable), Some(e(2)));
        // A pre-release never advances an epoch (6.3.5).
        assert_eq!(s.raise_to(e(1), Channel::Prerelease), None);
        // Already there, or past what this build writes: nothing to do.
        assert_eq!(s.raise_to(e(2), Channel::Stable), None);
        assert_eq!(s.raise_to(e(3), Channel::Stable), None);
        // A vault this build cannot fully read is never raised under it.
        let behind = Support::new(e(1), e(1), e(1)).expect("table");
        assert_eq!(behind.raise_to(e(2), Channel::Stable), None);
        // Expand-then-contract: writes lag reads_up_to, still raisable.
        let lagging = Support::new(e(3), e(2), e(1)).expect("table");
        assert_eq!(lagging.raise_to(e(1), Channel::Stable), Some(e(2)));
    }

    #[test]
    fn the_beta_and_its_stable_raise_differently() {
        // VERSIONING.md 6.3.5 and section 7: 0.2.0-beta.1 is a pre-release
        // channel build and never advances an epoch; the 0.2.0 stable does.
        let s = Support::new(e(2), e(2), e(1)).expect("table");
        assert_eq!(s.raise_to(e(1), Channel::of_version("0.2.0-beta.1")), None);
        assert_eq!(s.raise_to(e(1), Channel::of_version("0.2.0")), Some(e(2)));
    }
}
