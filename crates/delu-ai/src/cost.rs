//! Cost calculator over a small bundled price table, and the daily dollar cap.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::usage::Usage;

/// Money in millionths of a US dollar.
///
/// ```
/// use delu_ai::MicroUsd;
/// assert_eq!(MicroUsd(1_500_000).to_string(), "$1.5000");
/// ```
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct MicroUsd(pub u64);

impl fmt::Display for MicroUsd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Rounded to the nearest 100 micro-dollars (the fourth decimal), like
        // the usage rows sum: $0.007883 shows as $0.0079, never truncated.
        let units = self.0.saturating_add(50) / 100;
        write!(f, "${}.{:04}", units / 10_000, units % 10_000)
    }
}

/// List prices for one model, in micro-dollars per million tokens (so `$0.10` per `MTok` is
/// `100_000`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPrice {
    /// Fresh input.
    pub input: u64,
    /// Output (thinking included).
    pub output: u64,
    /// Cache read.
    pub cache_read: u64,
    /// Cache write, 5-minute (or default) TTL.
    pub cache_write_5m: u64,
    /// Cache write, long TTL.
    pub cache_write_1h: u64,
}

fn per_mtok(tokens: u32, price: u64) -> u128 {
    u128::from(tokens) * u128::from(price)
}

impl ModelPrice {
    /// The cost of `usage`, rounded up to a whole micro-dollar. A provider-reported cost wins.
    ///
    /// ```
    /// use delu_ai::{PriceTable, Usage};
    /// let table = PriceTable::bundled();
    /// let p = table.price_for("claude-haiku-5-5").unwrap();
    /// let u = Usage { input: 1_000_000, ..Usage::default() };
    /// assert_eq!(p.cost(&u).0, 100_000); // $0.10
    /// ```
    pub fn cost(&self, usage: &Usage) -> MicroUsd {
        if let Some(c) = usage.reported_cost {
            return c;
        }
        let w1h = usage.cache_write_1h.min(usage.cache_write);
        let w5m = usage.cache_write - w1h;
        let total = per_mtok(usage.input, self.input)
            + per_mtok(usage.output, self.output)
            + per_mtok(usage.cache_read, self.cache_read)
            + per_mtok(w5m, self.cache_write_5m)
            + per_mtok(w1h, self.cache_write_1h);
        let micro = total.div_ceil(1_000_000);
        MicroUsd(u64::try_from(micro).unwrap_or(u64::MAX))
    }
}

/// A table of model prices (models.dev style, a few entries).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PriceTable {
    entries: Vec<(String, ModelPrice)>,
}

const fn price(input: u64, output: u64, read: u64, w5m: u64, w1h: u64) -> ModelPrice {
    ModelPrice {
        input,
        output,
        cache_read: read,
        cache_write_5m: w5m,
        cache_write_1h: w1h,
    }
}

fn normalise(model: &str) -> String {
    let lower = model.trim().to_ascii_lowercase();
    let bare = lower.rsplit('/').next().unwrap_or(&lower);
    bare.replace('.', "-")
}

impl PriceTable {
    /// The bundled prices: the models.dev snapshot first (every model it prices), then the
    /// curated entries below, which win where they overlap (they carry the cache-write
    /// split and the harness models the snapshot may not know).
    pub fn bundled() -> Self {
        let mut entries: Vec<(String, ModelPrice)> = Vec::new();
        for provider in [
            crate::ProviderKind::Anthropic,
            crate::ProviderKind::OpenAi,
            crate::ProviderKind::Google,
            crate::ProviderKind::OpenRouter,
            crate::ProviderKind::OpenCodeGo,
            crate::ProviderKind::OpenCode,
            crate::ProviderKind::VercelAiGateway,
            crate::ProviderKind::LmStudio,
        ] {
            for model in crate::bundled_catalogue(&provider) {
                if let Some(price) = model.price {
                    let key = normalise(&model.id);
                    entries.retain(|(k, _)| *k != key);
                    entries.push((key, price));
                }
            }
        }
        let curated = [
            (
                "claude-haiku-5-5",
                price(100_000, 500_000, 10_000, 125_000, 200_000),
            ),
            (
                "claude-sonnet-5-5",
                price(2_000_000, 10_000_000, 100_000, 2_500_000, 4_000_000),
            ),
            (
                "gpt-6-1-terra",
                price(1_000_000, 5_000_000, 50_000, 1_250_000, 2_500_000),
            ),
            // ai.google.dev/gemini-api/docs/pricing, read 29 Dec 2026: the price from
            // 1 Jan 2027 (half that until then, so the cap counts high for two days).
            (
                "gemini-3-8-flash",
                price(1_500_000, 7_500_000, 150_000, 0, 0),
            ),
            (
                "gemini-3-6-flash",
                price(1_500_000, 7_500_000, 150_000, 0, 0),
            ),
            (
                "gemini-flash-latest",
                price(1_500_000, 7_500_000, 150_000, 0, 0),
            ),
            (
                "gemini-3-5-flash-lite",
                price(300_000, 2_500_000, 30_000, 0, 0),
            ),
            ("jev-1-14", price(42_000, 0, 0, 0, 0)),
            ("jev-1-13", price(42_000, 0, 0, 0, 0)),
            (
                "gpt-6-luna-decision",
                price(100_000, 0, 10_000, 125_000, 125_000),
            ),
            ("gemini-decision-1", price(100_000, 0, 0, 0, 0)),
            // OpenCode Go tier models (GET /v1/models, 4 Dec 2026). deepseek doubles on weekdays
            // 01:00-04:00 and 06:00-10:00 UTC; the table keeps the base price.
            ("deepseek-v4-1-flash", price(150_000, 600_000, 3_000, 0, 0)),
            ("hy4-flash", price(70_000, 281_000, 3_000, 0, 0)),
            // DeepSeek V4.1 Flash Free on OpenCode (Console models page, 13 Dec 2026), at $0.
            ("deepseek-v4-1-flash-free", price(0, 0, 0, 0, 0)),
        ];
        for (key, p) in curated {
            entries.retain(|(k, _)| *k != key);
            entries.push((key.to_owned(), p));
        }
        Self { entries }
    }

    /// Adds or replaces a model's price.
    #[must_use]
    pub fn with(mut self, model: &str, p: ModelPrice) -> Self {
        let key = normalise(model);
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push((key, p));
        self
    }

    /// The price for `model`: an exact match after dropping a `vendor/` prefix and treating
    /// `.` as `-`, else the longest entry the id extends with a dated or tagged suffix
    /// (`claude-haiku-5-5-20261001`, `...:free`).
    pub fn price_for(&self, model: &str) -> Option<ModelPrice> {
        let m = normalise(model);
        self.entries
            .iter()
            .filter(|(k, _)| {
                m == *k
                    || m.strip_prefix(k.as_str())
                        .is_some_and(|rest| rest.starts_with(['-', '@', ':']))
            })
            .max_by_key(|(k, _)| k.len())
            .map(|(_, p)| *p)
    }

    /// The cost of `usage` on `model`, or `None` for an unknown model with no reported cost.
    pub fn cost(&self, model: &str, usage: &Usage) -> Option<MicroUsd> {
        usage
            .reported_cost
            .or_else(|| self.price_for(model).map(|p| p.cost(usage)))
    }
}

/// The daily dollar cap. The day is a number the caller derives from its clock (days since the
/// epoch, in the user's time zone); spending resets when it changes.
///
/// ```
/// use delu_ai::{DailyBudget, MicroUsd};
/// let mut b = DailyBudget::new(MicroUsd(1_000));
/// b.record(7, MicroUsd(600));
/// assert!(b.allows(7, MicroUsd(400)));
/// assert!(!b.allows(7, MicroUsd(401)));
/// assert!(b.allows(8, MicroUsd(1_000)), "a new day starts empty");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DailyBudget {
    cap: MicroUsd,
    day: u64,
    spent: u64,
}

impl DailyBudget {
    /// A budget with the given cap per day.
    pub fn new(cap: MicroUsd) -> Self {
        Self {
            cap,
            day: 0,
            spent: 0,
        }
    }

    /// The cap.
    pub fn cap(&self) -> MicroUsd {
        self.cap
    }

    /// Changes the cap.
    pub fn set_cap(&mut self, cap: MicroUsd) {
        self.cap = cap;
    }

    /// Spent on `day`. A day before the latest one recorded counts as that day: a clock that
    /// stepped back must not reopen a cap already spent (C09-07).
    fn spent_on(&self, day: u64) -> u64 {
        if day <= self.day { self.spent } else { 0 }
    }

    /// Adds spending for `day`. A record for an earlier day than the latest one is added to
    /// the latest day, so the day's spending is never forgotten.
    pub fn record(&mut self, day: u64, cost: MicroUsd) {
        self.spent = self.spent_on(day).saturating_add(cost.0);
        self.day = self.day.max(day);
    }

    /// Spent so far on `day`.
    pub fn spent(&self, day: u64) -> MicroUsd {
        MicroUsd(self.spent_on(day))
    }

    /// What is left on `day`.
    pub fn remaining(&self, day: u64) -> MicroUsd {
        MicroUsd(self.cap.0.saturating_sub(self.spent_on(day)))
    }

    /// True when `estimate` still fits under the cap on `day`.
    pub fn allows(&self, day: u64, estimate: MicroUsd) -> bool {
        self.spent_on(day).saturating_add(estimate.0) <= self.cap.0
    }

    /// True once the cap is reached on `day`.
    pub fn exhausted(&self, day: u64) -> bool {
        self.spent_on(day) >= self.cap.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haiku_cached_run_matches_the_research_figure() {
        // 5.3k cached + 1.2k fresh input, 700 output: research A4 says about $0.00053.
        let t = PriceTable::bundled();
        let u = Usage {
            input: 1_200,
            cache_read: 5_300,
            output: 700,
            ..Usage::default()
        };
        let c = t.cost("claude-haiku-5-5", &u);
        // 1200*0.10 + 5300*0.01 + 700*0.50 = 120+53+350 micro-dollars-per-1000 -> 523
        assert_eq!(c, Some(MicroUsd(523)));
    }

    #[test]
    fn the_snapshot_prices_models_the_curated_table_does_not_know() {
        let t = PriceTable::bundled();
        // claude-opus-4-6 is only in the snapshot ($5 input / $25 output per MTok).
        let opus = t.price_for("claude-opus-4-6").expect("snapshot price");
        assert_eq!(opus.input, 5_000_000);
        assert_eq!(opus.output, 25_000_000);
        // The curated entry still wins where both know the model: its 1-hour
        // cache-write is 200_000, the snapshot's single figure is 125_000.
        let haiku = t.price_for("claude-haiku-5-5").expect("curated price");
        assert_eq!(haiku.cache_write_1h, 200_000);
        assert_eq!(haiku.cache_write_5m, 125_000);
    }

    #[test]
    fn sonnet_cold_write_splits_ttl() {
        let t = PriceTable::bundled();
        let u = Usage {
            input: 1_000_000,
            cache_write: 2_000_000,
            cache_write_1h: 1_000_000,
            ..Usage::default()
        };
        // 2.00 + 2.50 (5m) + 4.00 (1h)
        assert_eq!(
            t.cost("anthropic/claude-sonnet-5.5", &u),
            Some(MicroUsd(8_500_000))
        );
    }

    #[test]
    fn lookup_handles_prefix_dates_and_unknowns() {
        let t = PriceTable::bundled();
        assert!(t.price_for("claude-haiku-5-5-20261001").is_some());
        assert!(
            t.price_for("openrouter/anthropic/claude-haiku-5.5")
                .is_some()
        );
        assert!(t.price_for("claude-haiku-5-50").is_none(), "no boundary");
        assert!(t.price_for("mystery-model").is_none());
        assert_eq!(t.cost("mystery-model", &Usage::default()), None);
        let reported = Usage {
            reported_cost: Some(MicroUsd(9)),
            ..Usage::default()
        };
        assert_eq!(t.cost("mystery-model", &reported), Some(MicroUsd(9)));
        let longer = t
            .clone()
            .with("claude-haiku-5-5-fast", price(1, 1, 1, 1, 1));
        assert_eq!(
            longer.price_for("claude-haiku-5-5-fast-x").unwrap().input,
            1
        );
        assert_eq!(longer.price_for("claude-haiku-5-5").unwrap().input, 100_000);
    }

    #[test]
    fn jev_gate_call_is_a_few_hundredths_of_a_cent() {
        let t = PriceTable::bundled();
        let u = Usage {
            input: 500,
            ..Usage::default()
        };
        let c = t.cost("jev-1.14", &u).unwrap();
        assert_eq!(c, MicroUsd(21)); // $0.000021
    }

    #[test]
    fn free_ids_price_from_the_catalogue_never_from_the_suffix() {
        let t = PriceTable::bundled();
        // Listed free on OpenCode: the catalogue's own $0 entry prices it.
        assert_eq!(
            t.price_for("subq-savant-1.4-free"),
            Some(price(0, 0, 0, 0, 0))
        );
        // A paid provider's id that merely ends in `-free` is not inferred
        // free: it stays unpriced, so the daily cap counts it at the fallback.
        assert_eq!(t.price_for("some-new-model-free"), None);
        assert_eq!(
            t.cost(
                "some-new-model-free",
                &Usage {
                    input: 100_000,
                    ..Usage::default()
                }
            ),
            None
        );
        assert!(
            t.price_for("meta/muse-ember-1.1")
                .is_some_and(|p| p.input > 0),
            "the bare canonical id is priced at its listed paid price, never inferred free"
        );
        assert_eq!(
            t.cost(
                "subq-savant-1.4-free",
                &Usage {
                    input: 100_000,
                    output: 10_000,
                    ..Usage::default()
                }
            ),
            Some(MicroUsd(0))
        );
        let reported = Usage {
            reported_cost: Some(MicroUsd(7)),
            ..Usage::default()
        };
        assert_eq!(t.cost("subq-savant-1.4-free", &reported), Some(MicroUsd(7)));
    }

    #[test]
    fn cost_rounds_up_and_never_overflows() {
        let p = price(1, 0, 0, 0, 0);
        assert_eq!(
            p.cost(&Usage {
                input: 1,
                ..Usage::default()
            }),
            MicroUsd(1)
        );
        assert_eq!(p.cost(&Usage::default()), MicroUsd(0));
        let big = price(u64::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
        let u = Usage {
            input: u32::MAX,
            output: u32::MAX,
            ..Usage::default()
        };
        assert!(big.cost(&u).0 > 0);
    }

    #[test]
    fn display_formats_dollars() {
        assert_eq!(MicroUsd(0).to_string(), "$0.0000");
        assert_eq!(MicroUsd(523).to_string(), "$0.0005");
        // Rounding, not truncation: $0.007883 -> $0.0079, and the carry rolls
        // into the dollars ($0.999950 -> $1.0000).
        assert_eq!(MicroUsd(7_883).to_string(), "$0.0079");
        assert_eq!(MicroUsd(999_950).to_string(), "$1.0000");
        assert!(MicroUsd(u64::MAX).to_string().starts_with('$'));
    }

    #[test]
    fn budget_resets_each_day_and_saturates() {
        let mut b = DailyBudget::new(MicroUsd(100));
        b.record(1, MicroUsd(60));
        b.record(1, MicroUsd(40));
        assert!(b.exhausted(1));
        assert_eq!(b.remaining(1), MicroUsd(0));
        assert_eq!(b.spent(2), MicroUsd(0));
        assert!(!b.exhausted(2));
        b.record(2, MicroUsd(u64::MAX));
        b.record(2, MicroUsd(u64::MAX));
        assert_eq!(b.spent(2), MicroUsd(u64::MAX));
        b.set_cap(MicroUsd(5));
        assert_eq!(b.cap(), MicroUsd(5));
    }

    /// C09-07: a clock that steps back a day never reopens a cap already spent.
    #[test]
    fn a_record_for_an_earlier_day_keeps_todays_spending() {
        let mut b = DailyBudget::new(MicroUsd(1_000_000));
        b.record(7, MicroUsd(950_000));
        b.record(6, MicroUsd(10_000));
        assert_eq!(b.spent(7), MicroUsd(960_000));
        assert!(!b.allows(7, MicroUsd(1_000_000)));
        assert!(
            !b.allows(6, MicroUsd(100_000)),
            "an earlier day counts as today"
        );
        assert!(
            b.allows(8, MicroUsd(1_000_000)),
            "the next day still starts empty"
        );
    }
}
