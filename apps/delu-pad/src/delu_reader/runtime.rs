//! The reader's runtime rules that need no UI: the daily dollar cap with the usage behind it, and
//! the gates in front of an automatic run (BRIEF 5.2). The engine in `delu-ai` owns the cooldown,
//! the hourly cap and the paragraph rules; this adds what only the app knows: what a run cost,
//! whether the window is in front, and what the power state is.
//!
//! Time is passed in (Unix ms), never read here.

use delu_ai::{DailyBudget, EnvState, MicroUsd, ModelPrice, PriceTable, Usage};

const DAY_MS: u64 = 86_400_000;

/// What one relation check is expected to cost before any has run today: a cent is about ten Haiku checks.
const RELATION_ESTIMATE: u64 = 1_000;

/// The least a reader run is expected to cost for the daily cap's arithmetic: the same tenth of a
/// cent as a relation check, so a cap about to be used cannot let two runs through.
const AUTO_FLOOR: u64 = 1_000;

/// The ledger the reader and the relation checks share, so both spend from the one daily cap.
pub(crate) type SharedSpend = std::rc::Rc<std::cell::RefCell<Spend>>;

/// The price used for a model the table does not know, so the cap still bites. It is the
/// bundled Sonnet-class price: a deliberately high guess.
const FALLBACK: ModelPrice = ModelPrice {
    input: 2_000_000,
    output: 10_000_000,
    cache_read: 100_000,
    cache_write_5m: 2_500_000,
    cache_write_1h: 4_000_000,
};

/// What a call on `model` cost, the way [`Spend::record`] prices it: the reported cost when
/// the provider sent one, else the bundled table, else the Sonnet-class fallback for a model
/// the table does not know. Usage-log lines use this so a log never reads $0 for a call the
/// daily cap charged at the fallback price (only a genuinely free model prices at $0).
pub(crate) fn logged_cost(model: &str, usage: &Usage, local: bool) -> u64 {
    if local {
        return 0;
    }
    cost_of(&PriceTable::bundled(), model, usage)
}

fn cost_of(prices: &PriceTable, model: &str, usage: &Usage) -> u64 {
    prices
        .cost(model, usage)
        .unwrap_or_else(|| FALLBACK.cost(usage))
        .0
}

/// The day number (days since the epoch) for `now_ms` in a zone `tz_offset_ms` east of UTC.
pub(crate) fn day_number(now_ms: u64, tz_offset_ms: i64) -> u64 {
    let local = i128::from(now_ms) + i128::from(tz_offset_ms);
    u64::try_from(local.max(0)).unwrap_or(0) / DAY_MS
}

/// What the reader has spent today, and the cap on it.
#[derive(Clone, Debug)]
pub(crate) struct Spend {
    budget: DailyBudget,
    prices: PriceTable,
    tz_offset_ms: i64,
    runs: u32,
    run_day: u64,
    usage: Usage,
    /// The dearest run so far today: the guess for what the next one costs.
    dearest: MicroUsd,
    /// Room set aside for automatic runs that are still out: their cost is not recorded yet, so
    /// without this two runs could both pass a nearly used cap.
    reserved: MicroUsd,
    /// The current provider runs on this computer: runs count, dollars never do, and no
    /// dollar cap or estimate gates a run (the pace limits still live in the engine).
    local: bool,
}

impl Spend {
    /// A ledger with a cap in cents per day.
    pub(crate) fn new(cap_cents: u32, tz_offset_ms: i64) -> Self {
        Self {
            budget: DailyBudget::new(cents(cap_cents)),
            prices: PriceTable::bundled(),
            tz_offset_ms,
            runs: 0,
            run_day: 0,
            usage: Usage::default(),
            dearest: MicroUsd(0),
            reserved: MicroUsd(0),
            local: false,
        }
    }

    /// Picks up what was saved: `micro` spent and `runs` made on `day`.
    pub(crate) fn restore(&mut self, day: u64, micro: u64, runs: u32) {
        self.budget.record(day, MicroUsd(micro));
        self.run_day = day;
        self.runs = runs;
    }

    /// The cap changed in settings.
    pub(crate) fn set_cap_cents(&mut self, cap_cents: u32) {
        self.budget.set_cap(cents(cap_cents));
    }

    /// The chosen provider runs on this computer (or stopped doing so).
    pub(crate) fn set_local(&mut self, local: bool) {
        self.local = local;
    }

    /// True while the chosen provider runs on this computer.
    #[cfg(test)]
    pub(crate) fn is_local(&self) -> bool {
        self.local
    }

    /// Syncs the ledger to the saved choice (cap and local) in one place: note
    /// opens and settings changes both call it, so a provider saved before this
    /// launch prices its first runs $0 without waiting for a settings change.
    pub(crate) fn sync_to_prefs(&mut self, prefs: &crate::delu_settings::ReaderPrefs) {
        self.set_cap_cents(prefs.daily_cap_cents);
        self.set_local(prefs.provider.is_local());
    }

    /// Adds a finished run's usage; returns its cost. A model with no price counts at the
    /// fallback price. `local` is the provider that ran it, captured when the run
    /// started: a run priced by the choice at landing time would bill a local run
    /// as cloud dollars (or the reverse) after a mid-flight switch.
    pub(crate) fn record(
        &mut self,
        now_ms: u64,
        model: &str,
        usage: &Usage,
        local: bool,
    ) -> MicroUsd {
        let day = self.day(now_ms);
        let cost = if local {
            MicroUsd(0)
        } else {
            MicroUsd(cost_of(&self.prices, model, usage))
        };
        if self.run_day != day {
            self.run_day = day;
            self.runs = 0;
            self.usage = Usage::default();
            self.dearest = MicroUsd(0);
        }
        self.budget.record(day, cost);
        self.runs += 1;
        self.usage = self.usage.plus(*usage);
        self.dearest = self.dearest.max(cost);
        cost
    }

    /// A run the author stopped: the provider bills what it generated up to the stop, but a stream
    /// reports no usage before it ends (A09-08). It is charged what one run is expected to cost today
    /// (the dearest run so far, or the floor), so stopping runs again and again cannot spend past the
    /// cap. Returns the charge.
    pub(crate) fn record_stopped(&mut self, now_ms: u64, local: bool) -> MicroUsd {
        let day = self.day(now_ms);
        if local {
            if self.run_day != day {
                self.run_day = day;
                self.runs = 0;
                self.usage = Usage::default();
                self.dearest = MicroUsd(0);
            }
            self.runs += 1;
            return MicroUsd(0);
        }
        let estimate = self.auto_estimate(day);
        self.budget.record(day, estimate);
        estimate
    }

    fn day(&self, now_ms: u64) -> u64 {
        day_number(now_ms, self.tz_offset_ms)
    }

    /// Starts one relation check if both its caps allow it: its own hourly cap, and this ledger's daily
    /// dollar cap, the one Delu spends from too.
    pub(crate) fn start_relation_check(
        &self,
        gate: &mut delu_graph::RelationGate,
        now_ms: u64,
        pairs: u32,
    ) -> Result<(), delu_graph::Denied> {
        let day = self.day(now_ms);
        if self.local {
            // No dollars to cap: the hourly gate alone paces local pair checks.
            return gate.try_start(
                i64::try_from(now_ms).unwrap_or(i64::MAX),
                pairs,
                day,
                &DailyBudget::new(MicroUsd(u64::MAX)),
                MicroUsd(0),
            );
        }
        let estimate = self.dearest_today(day).max(MicroUsd(RELATION_ESTIMATE));
        gate.try_start(
            i64::try_from(now_ms).unwrap_or(i64::MAX),
            pairs,
            day,
            &self.budget,
            estimate,
        )
    }

    /// Starts one call of "Check the whole library", which the person pressed: only today's dollar
    /// cap holds it, and it takes nothing from the hour that paces what Delu starts by itself.
    pub(crate) fn start_pressed_check(&self, now_ms: u64) -> Result<(), delu_graph::Denied> {
        let day = self.day(now_ms);
        let estimate = self.dearest_today(day).max(MicroUsd(RELATION_ESTIMATE));
        if self.local || self.budget.allows(day, estimate) {
            Ok(())
        } else {
            Err(delu_graph::Denied::DailyBudget)
        }
    }

    /// True while another automatic run fits under today's cap, with the room already promised to
    /// runs still out counted against it.
    pub(crate) fn allows_auto(&self, now_ms: u64) -> bool {
        if self.local {
            return true;
        }
        let day = self.day(now_ms);
        let estimate = self.auto_estimate(day);
        !self.budget.exhausted(day)
            && self
                .budget
                .allows(day, MicroUsd(self.reserved.0.saturating_add(estimate.0)))
    }

    /// Sets aside room for one automatic run before it is sent. `None` when today's cap cannot
    /// hold one more; the reservation is given back with [`Spend::release_auto`] when it lands.
    pub(crate) fn reserve_auto(&mut self, now_ms: u64) -> Option<MicroUsd> {
        if self.local {
            return Some(MicroUsd(0));
        }
        let day = self.day(now_ms);
        let estimate = self.auto_estimate(day);
        if self.budget.exhausted(day)
            || !self
                .budget
                .allows(day, MicroUsd(self.reserved.0.saturating_add(estimate.0)))
        {
            return None;
        }
        self.reserved = MicroUsd(self.reserved.0.saturating_add(estimate.0));
        Some(estimate)
    }

    /// Gives a reservation back: the run landed (and its cost is recorded), failed, or never went.
    pub(crate) fn release_auto(&mut self, reserved: MicroUsd) {
        self.reserved = MicroUsd(self.reserved.0.saturating_sub(reserved.0));
    }

    /// What one automatic run is expected to cost: today's dearest, or a floor before any ran.
    fn auto_estimate(&self, day: u64) -> MicroUsd {
        self.dearest_today(day).max(MicroUsd(AUTO_FLOOR))
    }

    fn dearest_today(&self, day: u64) -> MicroUsd {
        if self.run_day == day {
            self.dearest
        } else {
            MicroUsd(0)
        }
    }

    /// Spent today.
    pub(crate) fn spent(&self, now_ms: u64) -> MicroUsd {
        self.budget.spent(self.day(now_ms))
    }

    /// The cap per day.
    pub(crate) fn cap(&self) -> MicroUsd {
        self.budget.cap()
    }

    /// (day, micro-dollars, runs) to save.
    pub(crate) fn snapshot(&self, now_ms: u64) -> (u64, u64, u32) {
        let d = self.day(now_ms);
        (d, self.budget.spent(d).0, self.today(now_ms).0)
    }

    /// Runs and token totals today (zero when nothing ran today).
    pub(crate) fn today(&self, now_ms: u64) -> (u32, Usage) {
        if self.run_day == self.day(now_ms) {
            (self.runs, self.usage)
        } else {
            (0, Usage::default())
        }
    }

    /// "4 checks today \u{b7} $0.21 of $1.00"; on this computer, "7 checks
    /// today". Money takes two decimals: under a cent reads "less than
    /// $0.01", and nothing spent shows no amount at all. The cache rate is
    /// not shown: it is jargon next to the count.
    pub(crate) fn summary(&self, now_ms: u64) -> String {
        let (runs, _usage) = self.today(now_ms);
        let checks = format!("{runs} check{}", if runs == 1 { "" } else { "s" });
        if self.local {
            return format!("{checks} today");
        }
        let spent = self.spent(now_ms).0;
        if spent == 0 {
            return format!("{checks} today");
        }
        let cap = self.cap();
        let capped = format!(
            "{:.2}",
            f64::from(u32::try_from(cap.0 / 10_000).unwrap_or(u32::MAX)) / 100.0
        );
        let cents = (spent + 5_000) / 10_000;
        let spent = if cents == 0 {
            "less than $0.01".to_owned()
        } else {
            format!("${}.{:02}", cents / 100, cents % 100)
        };
        format!("{checks} today \u{b7} {spent} of ${capped}")
    }
}

fn cents(c: u32) -> MicroUsd {
    MicroUsd(u64::from(c) * 10_000)
}

/// What the app can tell about the machine right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sensed {
    /// The window is in front and the page is visible.
    pub(crate) focused: bool,
    /// On battery power; `None` when this platform cannot say.
    pub(crate) on_battery: Option<bool>,
    /// Low-power mode; `None` when this platform cannot say.
    pub(crate) low_power: Option<bool>,
}

impl Sensed {
    /// The engine's view. Unknown power state counts as allowed (plugged in, not low power).
    pub(crate) fn env_state(self) -> EnvState {
        EnvState {
            focused: self.focused,
            on_battery: self.on_battery.unwrap_or(false),
            low_power: self.low_power.unwrap_or(false),
        }
    }

    /// True when the power gates (battery, low power) are what is holding automatic runs back.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the battery-gate tests check the power rule"
        )
    )]
    pub(crate) fn power_blocked(self, battery_manual_only: bool) -> bool {
        self.low_power == Some(true) || (battery_manual_only && self.on_battery == Some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_800_000_000_000;

    fn run(input: u32, output: u32) -> Usage {
        Usage {
            input,
            output,
            ..Usage::default()
        }
    }

    /// The usage log prices a call the way the cap does: an unpriced model counts at the
    /// fallback price (never $0), a genuinely free one at $0, and a reported cost wins.
    #[test]
    fn logged_cost_matches_the_spend_ledger_pricing() {
        let usage = run(1_000_000, 1_000_000);
        assert_eq!(
            logged_cost("a-model-the-table-does-not-know", &usage, false),
            FALLBACK.cost(&usage).0
        );
        assert!(FALLBACK.cost(&usage).0 > 0);
        // A `-free` suffix alone earns nothing: only a catalogue-listed free
        // model is $0, and an unlisted `x-free` id counts at the fallback.
        assert_eq!(logged_cost("subq-savant-1.4-free", &usage, false), 0);
        assert_eq!(
            logged_cost("some-new-model-free", &usage, false),
            FALLBACK.cost(&usage).0
        );
        assert!(logged_cost("deepseek-v4.1-flash", &usage, false) > 0);
        let reported = Usage {
            reported_cost: Some(MicroUsd(42)),
            ..usage
        };
        assert_eq!(
            logged_cost("a-model-the-table-does-not-know", &reported, false),
            42
        );
        // A local model is never priced, not even at the fallback or a reported cost.
        assert_eq!(
            logged_cost("a-model-the-table-does-not-know", &usage, true),
            0
        );
        assert_eq!(
            logged_cost("a-model-the-table-does-not-know", &reported, true),
            0
        );
    }

    /// A local provider records runs but no dollars: the summary carries no money, the
    /// cap never gates its runs, and a stopped run still counts as a run.
    #[test]
    fn a_local_provider_records_runs_without_money() {
        let mut s = Spend::new(1, 0);
        s.set_local(true);
        assert!(s.is_local());
        let cost = s.record(T0, "llama3.1:8b", &run(1_000_000, 1_000_000), true);
        assert_eq!(cost, MicroUsd(0));
        assert_eq!(s.spent(T0), MicroUsd(0));
        assert_eq!(
            s.summary(T0),
            "1 check today",
            "runs count, money does not show"
        );
        assert!(s.allows_auto(T0));
        assert_eq!(s.reserve_auto(T0), Some(MicroUsd(0)));
        assert_eq!(s.record_stopped(T0, true), MicroUsd(0));
        assert_eq!(s.spent(T0), MicroUsd(0));
        assert!(
            s.summary(T0).starts_with("2 checks today"),
            "a stopped local run counts: {}",
            s.summary(T0)
        );
        // Back on a cloud provider the fallback pricing returns at once.
        s.set_local(false);
        assert!(
            s.record(
                T0,
                "a-model-the-table-does-not-know",
                &run(1_000_000, 1_000_000),
                false
            )
            .0 > 0
        );
    }

    /// From launch, with no settings change: syncing the ledger to a saved local
    /// choice makes its first runs $0 and the summary money-free (the wiring the
    /// launch bug missed).
    #[test]
    fn a_saved_local_choice_records_zero_from_launch() {
        let mut prefs = crate::delu_settings::ReaderPrefs::default();
        prefs.provider = crate::delu_settings::Provider::OnThisComputer;
        let mut s = Spend::new(1, 0);
        assert!(!s.is_local(), "a fresh ledger starts cloud-shaped");
        s.sync_to_prefs(&prefs);
        assert!(s.is_local());
        assert_eq!(s.summary(T0), "0 checks today");
        assert_eq!(
            s.record(T0, "llama3.1:8b", &run(1_000_000, 1_000_000), true),
            MicroUsd(0)
        );
        assert_eq!(s.spent(T0), MicroUsd(0));
    }

    /// A run is priced by the provider that started it: switching the choice
    /// mid-flight does not reprice what already ran, either direction.
    #[test]
    fn a_run_is_priced_by_the_provider_that_ran_it() {
        let mut s = Spend::new(100, 0);
        // Current choice: cloud. The finished run was local.
        assert_eq!(
            s.record(T0, "llama3.1:8b", &run(1_000_000, 1_000_000), true),
            MicroUsd(0)
        );
        assert_eq!(s.record_stopped(T0, true), MicroUsd(0));
        // Current choice: local. The finished run was cloud.
        s.set_local(true);
        assert!(
            s.record(T0, "claude-haiku-5-5", &run(1_000_000, 0), false)
                .0
                > 0,
            "a cloud run landing after a switch to local still bills"
        );
    }

    /// A09-08: every stopped run counts toward the cap, so stopping repeatedly reaches it.
    #[test]
    fn a_stopped_run_is_charged_an_estimate() {
        let mut s = Spend::new(1, 0);
        assert_eq!(s.record_stopped(T0, false), MicroUsd(AUTO_FLOOR));
        assert_eq!(s.spent(T0), MicroUsd(AUTO_FLOOR));
        // the dearest run of the day is the estimate once one has landed
        let dear = s.record(T0, "claude-haiku-5-5", &run(100_000, 0), false);
        assert_eq!(s.record_stopped(T0, false), dear.max(MicroUsd(AUTO_FLOOR)));
        let mut stops = 0;
        while s.allows_auto(T0) && stops < 1_000 {
            s.record_stopped(T0, false);
            stops += 1;
        }
        assert!(
            !s.allows_auto(T0),
            "stopping again and again reaches the cap"
        );
    }

    #[test]
    fn days_follow_the_zone() {
        assert_eq!(day_number(0, 0), 0);
        assert_eq!(day_number(DAY_MS - 1, 0), 0);
        assert_eq!(day_number(DAY_MS - 1, 60_000), 1);
        assert_eq!(day_number(0, -60_000), 0, "never below day 0");
    }

    #[test]
    fn cost_comes_from_the_price_table() {
        let mut s = Spend::new(100, 0);
        // 1 000 000 input tokens of Haiku 5.5 is $0.10
        assert_eq!(
            s.record(T0, "claude-haiku-5-5", &run(1_000_000, 0), false),
            MicroUsd(100_000)
        );
        assert_eq!(s.spent(T0), MicroUsd(100_000));
        assert!(s.allows_auto(T0));
    }

    #[test]
    fn an_unknown_model_is_charged_at_the_fallback_not_for_free() {
        let mut s = Spend::new(100, 0);
        let c = s.record(T0, "some-new-model", &run(1_000_000, 0), false);
        assert_eq!(c, MicroUsd(2_000_000));
    }

    #[test]
    fn a_reported_cost_wins() {
        let mut s = Spend::new(100, 0);
        let u = Usage {
            input: 1_000_000,
            reported_cost: Some(MicroUsd(5)),
            ..Usage::default()
        };
        assert_eq!(s.record(T0, "claude-haiku-5-5", &u, false), MicroUsd(5));
    }

    #[test]
    fn the_daily_cap_shuts_automatic_runs_and_a_new_day_reopens_them() {
        // cap 20 cents; each run costs 10 cents
        let mut s = Spend::new(20, 0);
        let u = run(1_000_000, 0);
        s.record(T0, "claude-haiku-5-5", &u, false);
        assert!(
            s.allows_auto(T0),
            "10 of 20 cents spent and the next run is expected to cost 10"
        );
        s.record(T0 + 1, "claude-haiku-5-5", &u, false);
        assert!(!s.allows_auto(T0 + 2), "the cap is reached");
        assert!(s.allows_auto(T0 + DAY_MS), "tomorrow starts empty");
        assert_eq!(s.today(T0 + DAY_MS).0, 0);
        assert_eq!(s.today(T0).0, 2);
    }

    #[test]
    fn the_next_run_must_fit_under_the_cap() {
        // cap 15 cents: after one 10 cent run another 10 would overshoot
        let mut s = Spend::new(15, 0);
        s.record(T0, "claude-haiku-5-5", &run(1_000_000, 0), false);
        assert!(!s.allows_auto(T0 + 1));
    }

    /// Two automatic runs that start before either lands cannot both pass a cap that holds one of
    /// them: the first reserves the room the next would need.
    #[test]
    fn an_automatic_run_reserves_its_room_before_it_is_sent() {
        let mut s = Spend::new(20, 0);
        s.record(T0, "claude-haiku-5-5", &run(1_000_000, 0), false);
        let first = s.reserve_auto(T0).expect("ten of twenty cents fit");
        assert!(!s.allows_auto(T0), "the room is promised: no second run");
        assert_eq!(s.reserve_auto(T0), None, "a second run would overshoot");
        s.release_auto(first);
        assert!(s.allows_auto(T0), "given back, the room is there");
        assert!(s.reserve_auto(T0).is_some());
    }

    #[test]
    fn a_zero_cap_means_no_automatic_runs() {
        assert!(!Spend::new(0, 0).allows_auto(T0));
    }

    #[test]
    fn spending_survives_a_restart_on_the_same_day_only() {
        let mut s = Spend::new(100, 0);
        let (day, micro) = (day_number(T0, 0), 1_500_000);
        s.restore(day, micro, 3);
        assert_eq!(s.spent(T0), MicroUsd(1_500_000));
        assert!(!s.allows_auto(T0), "already over $1.00");
        assert_eq!(
            s.today(T0).0,
            3,
            "the run count survives the restart too (UI audit F13)"
        );
        assert_eq!(s.spent(T0 + DAY_MS), MicroUsd(0));
        assert_eq!(s.snapshot(T0), (day, 1_500_000, 3));
    }

    #[test]
    fn the_summary_names_checks_cost_and_cap() {
        let mut s = Spend::new(100, 0);
        s.record(
            T0,
            "claude-haiku-5-5",
            &Usage {
                input: 200,
                cache_read: 800,
                output: 100,
                ..Usage::default()
            },
            false,
        );
        let t = s.summary(T0);
        assert!(t.starts_with("1 check today"), "{t}");
        assert!(t.contains("less than $0.01 of $1.00"), "{t}");
        assert!(!t.contains("cache"), "{t}");
        // Nothing spent shows no amount; a cent or more takes two decimals.
        let fresh = Spend::new(100, 0);
        assert_eq!(fresh.summary(T0), "0 checks today");
        let mut pricey = Spend::new(100, 0);
        pricey.record(
            T0,
            "claude-haiku-5-5",
            &Usage {
                input: 200_000,
                output: 100_000,
                ..Usage::default()
            },
            false,
        );
        let t = pricey.summary(T0);
        assert!(
            t.contains("of $1.00") && !t.contains("less than") && !t.contains("0.0000"),
            "two-decimal money: {t}"
        );
        let mut local = Spend::new(100, 0);
        local.local = true;
        local.record(T0, "qwen3:4b", &Usage::default(), true);
        assert_eq!(local.summary(T0), "1 check today");
    }

    #[test]
    fn unknown_power_state_counts_as_allowed() {
        let s = Sensed {
            focused: true,
            on_battery: None,
            low_power: None,
        };
        assert_eq!(
            s.env_state(),
            EnvState {
                focused: true,
                on_battery: false,
                low_power: false
            }
        );
        assert!(!s.power_blocked(true));
        let b = Sensed {
            focused: true,
            on_battery: Some(true),
            low_power: Some(false),
        };
        assert!(b.power_blocked(true) && !b.power_blocked(false));
        assert!(b.env_state().on_battery);
        assert!(
            Sensed {
                low_power: Some(true),
                ..b
            }
            .power_blocked(false)
        );
    }
}
