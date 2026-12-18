//! Stops: a failed call's reason to hold automatic reads, kept as a fact
//! about what was asked instead of a switch somebody must remember to turn
//! back on.
//!
//! A stop records the provider, the model, a non-reversible fingerprint of
//! the key or sign-in (never the key), the reason and the end. Whether it
//! holds is worked out at the moment of the check against what a call would
//! use now ([`Stop::holds`], [`StopSubject`]): changing the model, the key
//! or the provider ends it by itself, and going back brings back only what
//! is still true.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ProviderKind;

/// Why automatic calls are held, as the failure said it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StopReason {
    /// A reason this build does not know (an older or newer settings file):
    /// it is ignored, never guessed at.
    #[default]
    Unknown,
    /// The provider's quota was used up.
    Quota,
    /// A subscription plan refused the call.
    Plan,
    /// The key was refused.
    Auth,
    /// The provider asked Delu to slow down.
    RateLimit,
    /// The provider no longer offers the model.
    ModelGone,
    /// The key store did not answer (the person refused the system prompt, or a locked
    /// keychain stayed locked). It holds every automatic read until a person acts: a
    /// press on Check me, Try again, a replaced key, a sign-in, or a restart. It is never
    /// saved to the settings, so a restart asks fresh.
    KeyUnreachable,
}

impl StopReason {
    /// The stable name kept in settings. Never shown to a person.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Quota => "quota",
            Self::Plan => "plan",
            Self::Auth => "auth",
            Self::RateLimit => "rate-limit",
            Self::ModelGone => "model-gone",
            Self::KeyUnreachable => "key-unreachable",
        }
    }

    /// The reason a stored name means; anything this build does not know
    /// reads as [`Self::Unknown`] and holds nothing.
    pub fn from_name(s: &str) -> Self {
        match s {
            "quota" => Self::Quota,
            "plan" => Self::Plan,
            "auth" => Self::Auth,
            "rate-limit" => Self::RateLimit,
            "model-gone" => Self::ModelGone,
            "key-unreachable" => Self::KeyUnreachable,
            _ => Self::Unknown,
        }
    }

    /// Whether the stop is about the model itself (matched by provider and
    /// model) rather than the key (matched by provider and key fingerprint).
    pub const fn is_model(self) -> bool {
        matches!(self, Self::ModelGone)
    }

    /// Whether the stop lasts for this run of the app only: it is never kept in the
    /// settings, so a restart starts without it.
    pub const fn is_session_only(self) -> bool {
        matches!(self, Self::KeyUnreachable)
    }
}

impl Serialize for StopReason {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StopReason {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(Self::from_name(&name))
    }
}

/// One stop: what the failed call asked, why, and until when it stays true.
///
/// Kept in settings (plain JSON values) so a restart remembers it. `key` is
/// a non-reversible fingerprint of the key or sign-in, never the key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    /// The provider the failed call went to.
    pub provider: ProviderKind,
    /// The model the failed call asked for.
    #[serde(default)]
    pub model: String,
    /// A non-reversible fingerprint of the key or sign-in the call used.
    #[serde(default)]
    pub key: String,
    /// Why it stopped.
    #[serde(default)]
    pub reason: StopReason,
    /// When it ends, ms since the epoch. Every stop has one: waiting always
    /// ends it, at the latest by this time (an older build's record with no
    /// end reads as already over, never as a stop that lasts for good).
    #[serde(default, deserialize_with = "end_from_json")]
    pub until_ms: u64,
    /// How long it was set for: the most it may run from now, so a clock set
    /// back cannot stretch it past its own length.
    #[serde(default)]
    pub length_ms: u64,
}

/// Reads an end written by an older build as `null` (a stop that never
/// ended): it reads as already over, so an upgrade can never revive a stop
/// that lasts for good.
fn end_from_json<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Ok(Option::<u64>::deserialize(d)?.unwrap_or_default())
}

impl Stop {
    /// A stop raised at `now_ms`: it holds until `until_ms` (a time at or
    /// before `now_ms` makes one that holds nothing).
    pub fn new(
        provider: ProviderKind,
        model: String,
        key: String,
        reason: StopReason,
        until_ms: u64,
        now_ms: u64,
    ) -> Self {
        Self {
            provider,
            model,
            key,
            reason,
            until_ms,
            length_ms: until_ms.saturating_sub(now_ms),
        }
    }

    /// The instant this stop ends as seen from `now_ms`: its own end, never
    /// further off than its length from now (a clock set back one year must
    /// not show, or wake for, a year of the stop).
    pub fn end_from(&self, now_ms: u64) -> u64 {
        self.until_ms.min(now_ms.saturating_add(self.length_ms))
    }

    /// Brings the stored end back to one length from `now_ms` when the
    /// clock put it further off: the check above alone would keep extending
    /// it at every look, so the host repairs the record once. A clock set
    /// back then costs at most the stop's own length, never the setback.
    /// Returns whether it changed.
    pub fn repair(&mut self, now_ms: u64) -> bool {
        if self.until_ms.saturating_sub(now_ms) > self.length_ms {
            self.until_ms = now_ms.saturating_add(self.length_ms);
            true
        } else {
            false
        }
    }

    /// Whether this stop still says something about `subject` at `now_ms`:
    /// the same provider and model, the same key too for a key stop, with
    /// its time not over.
    pub fn holds(&self, now_ms: u64, subject: &StopSubject) -> bool {
        // A reason this build does not know (an older or newer settings
        // file) is ignored: it never blocks anything.
        if self.reason == StopReason::Unknown {
            return false;
        }
        if subject.provider.as_ref() != Some(&self.provider) || self.model != subject.model {
            return false;
        }
        if !self.reason.is_model() && self.key != subject.key {
            return false;
        }
        now_ms < self.end_from(now_ms)
    }
}

/// The most stop records kept in settings: a handful of subjects, so the
/// saved file stays small.
pub const MAX_SAVED_STOPS: usize = 8;

/// The stops worth keeping in settings at `now_ms`: a known reason, still
/// true or with an end to come, one record per subject and reason (the
/// newest), capped at [`MAX_SAVED_STOPS`] (oldest dropped first). An unknown
/// reason from another build is ignored here too.
pub fn retained_stops(stops: &[Stop], now_ms: u64) -> Vec<Stop> {
    let mut kept: Vec<Stop> = Vec::new();
    for s in stops.iter().rev() {
        if s.reason == StopReason::Unknown || s.reason.is_session_only() {
            continue;
        }
        if s.end_from(now_ms) <= now_ms {
            continue;
        }
        let same = kept.iter().any(|k| {
            k.provider == s.provider && k.model == s.model && k.key == s.key && k.reason == s.reason
        });
        if !same {
            kept.push(s.clone());
        }
        if kept.len() == MAX_SAVED_STOPS {
            break;
        }
    }
    kept.reverse();
    kept
}

/// What a call would use now, to match stops against: the provider, the
/// model and a non-reversible fingerprint of the key or sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopSubject {
    /// The provider of the next call (`None` until the host sets one: it
    /// matches nothing).
    pub provider: Option<ProviderKind>,
    /// The model of the next call.
    pub model: String,
    /// A non-reversible fingerprint of its key or sign-in.
    pub key: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: u64 = 86_400_000;

    fn subject(provider: ProviderKind, model: &str, key: &str) -> StopSubject {
        StopSubject {
            provider: Some(provider),
            model: model.into(),
            key: key.into(),
        }
    }

    fn quota(now: u64) -> Stop {
        Stop::new(
            ProviderKind::Anthropic,
            "m".into(),
            "k1".into(),
            StopReason::Quota,
            now + 60_000,
            now,
        )
    }

    #[test]
    fn a_key_stop_follows_the_provider_model_and_key() {
        let s = quota(1_000);
        assert!(s.holds(1_000, &subject(ProviderKind::Anthropic, "m", "k1")));
        assert!(!s.holds(1_000, &subject(ProviderKind::Anthropic, "other", "k1")));
        assert!(!s.holds(1_000, &subject(ProviderKind::OpenAi, "m", "k1")));
        assert!(!s.holds(1_000, &subject(ProviderKind::Anthropic, "m", "k2")));
        assert!(!s.holds(61_000, &subject(ProviderKind::Anthropic, "m", "k1")));
    }

    #[test]
    fn a_model_stop_follows_the_model_and_still_ends() {
        let s = Stop::new(
            ProviderKind::Anthropic,
            "m".into(),
            "k1".into(),
            StopReason::ModelGone,
            DAY_MS,
            1_000,
        );
        assert!(s.holds(DAY_MS - 1, &subject(ProviderKind::Anthropic, "m", "k9")));
        assert!(!s.holds(1_000, &subject(ProviderKind::Anthropic, "other", "k1")));
        assert_eq!(s.end_from(1_000), DAY_MS, "a day, not for ever");
        assert!(!s.holds(DAY_MS, &subject(ProviderKind::Anthropic, "m", "k9")));
    }

    #[test]
    fn a_key_unreachable_stop_is_never_kept_for_a_restart() {
        let s = Stop::new(
            ProviderKind::Anthropic,
            "m".into(),
            "k1".into(),
            StopReason::KeyUnreachable,
            DAY_MS,
            1_000,
        );
        assert!(s.holds(2_000, &subject(ProviderKind::Anthropic, "m", "k1")));
        // A replaced key (another fingerprint) ends it by itself.
        assert!(!s.holds(2_000, &subject(ProviderKind::Anthropic, "m", "k2")));
        assert!(retained_stops(&[s], 2_000).is_empty());
        assert_eq!(
            StopReason::from_name("key-unreachable"),
            StopReason::KeyUnreachable
        );
    }

    #[test]
    fn an_old_record_without_an_end_reads_as_over() {
        // An older build wrote no end for a gone model; it must never
        // revive as a stop that lasts for good.
        let json = r#"{"provider":{"type":"anthropic"},"model":"m","key":"k","reason":"model-gone","until_ms":null}"#;
        let s: Stop = serde_json::from_str(json).unwrap();
        assert!(!s.holds(1_000, &subject(ProviderKind::Anthropic, "m", "k")));
        assert!(retained_stops(&[s], 1_000).is_empty());
    }

    #[test]
    fn a_clock_set_back_never_stretches_a_stop() {
        let mut s = quota(10_000); // until 70_000, one minute long
        // Clock set back an hour: the end reads one length from now, not the stored end.
        assert_eq!(s.end_from(1_000), 61_000);
        // The host repairs the record once; the stop then ends a length from the new now.
        assert!(s.repair(1_000));
        assert_eq!(s.until_ms, 61_000);
        assert!(!s.repair(1_000), "nothing left to repair");
        assert!(s.holds(1_000, &subject(ProviderKind::Anthropic, "m", "k1")));
        assert!(!s.holds(61_000, &subject(ProviderKind::Anthropic, "m", "k1")));
    }

    #[test]
    fn an_unknown_reason_holds_nothing_and_parses_leniently() {
        assert_eq!(StopReason::from_name("quota"), StopReason::Quota);
        assert_eq!(
            StopReason::from_name("from-a-newer-build"),
            StopReason::Unknown
        );
        let mut s = quota(0);
        s.reason = StopReason::Unknown;
        assert!(!s.holds(0, &subject(ProviderKind::Anthropic, "m", "k1")));
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"reason\":\"unknown\""));
        let back: Stop = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }
}
