//! What the relation checks cost, kept locally for the token report (docs/research/research-tokens-evals.md
//! A3.12). Never sent anywhere. Bounded: the last [`KEEP`] checks, rewritten whole.

use std::collections::VecDeque;

use delu_ai::Usage;
use serde::{Deserialize, Serialize};

/// How many checks are remembered.
pub(crate) const KEEP: usize = 200;

/// One relation check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct UsageRecord {
    /// When it was sent, Unix ms. Written then, so a call that fails or is cut off by a quit
    /// still counts toward the hour.
    pub(crate) at: i64,
    /// Provider and model, `anthropic/claude-haiku-5-5`.
    pub(crate) model: String,
    /// Tokens read from the cache.
    pub(crate) cache_read: u32,
    /// Tokens written to the cache.
    pub(crate) cache_write: u32,
    /// Input tokens that were not cached.
    pub(crate) uncached: u32,
    /// Output tokens (reasoning included).
    pub(crate) output: u32,
    /// Reasoning tokens (should be 0: thinking is off).
    pub(crate) reasoning: u32,
    /// Cache lifetime asked for, `1h`.
    pub(crate) ttl: String,
    /// How long the call took.
    pub(crate) ms: u64,
    /// What it cost, millionths of a dollar. 0 for a test double.
    pub(crate) cost_micro: u64,
    /// Pairs sent.
    pub(crate) pairs: u8,
    /// Proposals that passed the local checks.
    pub(crate) proposed: u8,
    /// True for a call a test double answered (never in the app). Older builds stored this as
    /// `mock`; the alias still reads those lines.
    #[serde(alias = "mock")]
    pub(crate) test_double: bool,
    /// Part of "Check the whole library", which the person pressed: not counted in the hour,
    /// which paces only what Delu starts by itself.
    #[serde(default)]
    pub(crate) pressed: bool,
}

impl UsageRecord {
    /// A record from a finished call.
    pub(crate) fn new(
        at: i64,
        model: &str,
        usage: &Usage,
        ms: u64,
        cost_micro: u64,
        pairs: usize,
        proposed: usize,
        test_double: bool,
    ) -> Self {
        Self {
            at,
            model: model.to_owned(),
            cache_read: usage.cache_read,
            cache_write: usage.cache_write,
            uncached: usage.input,
            output: usage.output,
            reasoning: usage.reasoning,
            ttl: "1h".to_owned(),
            ms,
            cost_micro,
            pairs: u8::try_from(pairs).unwrap_or(u8::MAX),
            proposed: u8::try_from(proposed).unwrap_or(u8::MAX),
            test_double,
            pressed: false,
        }
    }

    /// The same record, marked as part of a check the person pressed (see [`Self::pressed`]).
    pub(crate) fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }
}

/// The recent checks.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct UsageLedger {
    records: VecDeque<UsageRecord>,
}

impl UsageLedger {
    /// Reads a saved ledger (JSON lines); lines that do not parse are skipped.
    pub(crate) fn parse(text: &str) -> Self {
        let mut records: VecDeque<UsageRecord> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        while records.len() > KEEP {
            records.pop_front();
        }
        Self { records }
    }

    /// The ledger as JSON lines.
    pub(crate) fn to_text(&self) -> String {
        self.records
            .iter()
            .filter_map(|r| serde_json::to_string(r).ok())
            .map(|l| l + "\n")
            .collect()
    }

    /// Adds a record, forgetting the oldest beyond [`KEEP`].
    pub(crate) fn push(&mut self, r: UsageRecord) {
        self.records.push_back(r);
        while self.records.len() > KEEP {
            self.records.pop_front();
        }
    }

    /// Fills in the record of the call sent at `r.at`; adds it when there is none.
    pub(crate) fn settle(&mut self, r: UsageRecord) {
        match self.records.iter_mut().rev().find(|x| x.at == r.at) {
            Some(x) => *x = r,
            None => self.push(r),
        }
    }

    /// The records, oldest first.
    pub(crate) fn records(&self) -> impl Iterator<Item = &UsageRecord> {
        self.records.iter()
    }

    #[cfg(test)]
    pub(crate) fn hit_rate(&self) -> Option<f64> {
        let (mut read, mut all) = (0_u64, 0_u64);
        for r in self.records.iter().filter(|r| !r.test_double) {
            read += u64::from(r.cache_read);
            all += u64::from(r.cache_read) + u64::from(r.cache_write) + u64::from(r.uncached);
        }
        (all > 0).then(|| read as f64 / all as f64)
    }

    #[cfg(test)]
    pub(crate) fn cache_layout_suspect(&self) -> bool {
        let real: Vec<&UsageRecord> = self
            .records
            .iter()
            .rev()
            .filter(|r| !r.test_double)
            .take(3)
            .collect();
        real.len() == 3 && real.iter().all(|r| r.cache_write > 0 && r.cache_read == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(read: u32, write: u32, test_double: bool) -> UsageRecord {
        let u = Usage {
            input: 100,
            cache_read: read,
            cache_write: write,
            output: 50,
            ..Usage::default()
        };
        UsageRecord::new(
            1,
            "anthropic/claude-haiku-5-5",
            &u,
            900,
            700,
            5,
            1,
            test_double,
        )
    }

    #[test]
    fn delu_the_ledger_is_bounded_round_trips_and_reports_the_hit_rate() {
        let mut l = UsageLedger::default();
        for _ in 0..(KEEP + 10) {
            l.push(rec(800, 0, false));
        }
        assert_eq!(l.records().count(), KEEP);
        let back = UsageLedger::parse(&l.to_text());
        assert_eq!(back, l);
        let rate = l.hit_rate().unwrap();
        assert!((rate - 800.0 / 900.0).abs() < 1e-9);
        assert_eq!(UsageLedger::parse("not json\n").records().count(), 0);
    }

    #[test]
    fn delu_three_writes_without_a_read_flag_the_layout_and_a_test_double_does_not_count() {
        let mut l = UsageLedger::default();
        for _ in 0..3 {
            l.push(rec(0, 500, false));
        }
        assert!(l.cache_layout_suspect());
        l.push(rec(0, 0, true));
        assert!(l.cache_layout_suspect(), "a test double is ignored");
        l.push(rec(500, 0, false));
        assert!(!l.cache_layout_suspect());
        assert_eq!(UsageLedger::default().hit_rate(), None);
    }
}
