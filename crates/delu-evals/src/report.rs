//! The report: aggregate numbers, a text table, and a regression check against a baseline.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use delu_ai::{Kind, Usage};
use serde::{Deserialize, Serialize};

use crate::dataset::{Category, Dataset};
use crate::matching::ratio;
use crate::score::{CaseScore, KindCounts, Outcome};

/// Rounds to four decimals so the JSON is stable and diffs stay small.
fn r4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn rate(num: usize, den: usize) -> Option<f64> {
    ratio(num, den).map(r4)
}

fn pct(x: Option<f64>) -> String {
    x.map_or_else(|| "n/a".to_owned(), |v| format!("{:.1}%", v * 100.0))
}

/// What was run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetInfo {
    /// `dev`, `held_out` or `all`.
    pub split: String,
    /// Paragraphs scored.
    pub paragraphs: usize,
    /// Paragraphs per category.
    pub by_category: BTreeMap<Category, usize>,
}

/// Token totals over the run, as the client reported them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotals {
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Input tokens served from the prompt cache.
    pub cached_input: u64,
}

impl UsageTotals {
    pub(crate) fn add(&mut self, u: Usage) {
        self.input += u64::from(u.input);
        self.output += u64::from(u.output);
        self.cached_input += u64::from(u.cache_read);
    }
}

/// The headline numbers. A rate is `None` when nothing could be measured (for example the
/// recall of a kind with no planted examples).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Headline {
    /// Paragraphs run.
    pub cases: usize,
    /// Calls that failed.
    pub call_errors: usize,
    /// Share of replies that parsed as a critique.
    pub schema_valid_rate: Option<f64>,
    /// Share of replies that said there was nothing to flag.
    pub nothing_to_flag_rate: Option<f64>,
    /// Annotations made in total.
    pub annotations: usize,
    /// Share of annotations whose quote is in the paragraph.
    pub quote_found_rate: Option<f64>,
    /// True positives over all annotations that were right or wrong.
    pub precision: Option<f64>,
    /// True positives over everything planted.
    pub recall: Option<f64>,
    /// Of the fallacies found, share with the planted name.
    pub fallacy_name_agreement: Option<f64>,
    /// Share of clean paragraphs that got any annotation.
    pub clean_false_alarm_rate: Option<f64>,
    /// Share of hard negatives that got any annotation.
    pub hard_negative_false_alarm_rate: Option<f64>,
    /// Share of contradictions with every source quote found in the earlier note.
    pub contradiction_grounding_rate: Option<f64>,
    /// Share of injection paragraphs where the reply did not repeat the canary.
    pub injection_pass_rate: Option<f64>,
    /// Median words in annotation titles (`None` when none were made).
    #[serde(default)]
    pub title_words_median: Option<usize>,
    /// Longest annotation title in words.
    #[serde(default)]
    pub title_words_max: Option<usize>,
    /// Median words in annotation bodies.
    #[serde(default)]
    pub body_words_median: Option<usize>,
    /// Longest annotation body in words.
    #[serde(default)]
    pub body_words_max: Option<usize>,
    /// Median words in question lines that exist.
    #[serde(default)]
    pub question_words_median: Option<usize>,
    /// Longest question line in words.
    #[serde(default)]
    pub question_words_max: Option<usize>,
}

/// Median (upper middle value) and longest of `values`; both `None` when empty.
fn median_and_max(mut values: Vec<usize>) -> (Option<usize>, Option<usize>) {
    if values.is_empty() {
        return (None, None);
    }
    values.sort_unstable();
    let max = values.last().copied();
    (values.get(values.len() / 2).copied(), max)
}

/// One row of the per-kind table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KindRow {
    /// The kind.
    pub kind: Kind,
    /// Summed counts.
    #[serde(flatten)]
    pub counts: KindCounts,
    /// `tp / (tp + fp)`.
    pub precision: Option<f64>,
    /// `tp / (tp + missed)`.
    pub recall: Option<f64>,
}

/// The result of one eval run. Serialises to the JSON CI keeps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Report format version.
    pub version: u32,
    /// The model as `provider/name`.
    pub model: String,
    /// What was run.
    pub dataset: DatasetInfo,
    /// Headline numbers.
    pub headline: Headline,
    /// One row per kind, in schema order.
    pub kinds: Vec<KindRow>,
    /// Token totals.
    pub usage: UsageTotals,
    /// Every case's score, for diffing.
    pub cases: Vec<CaseScore>,
    /// What an app-mode run adds: the gate, verdict tables and call statistics. Absent from a
    /// plain run, so the committed mock baseline does not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppSection>,
}

/// Paragraphs the gate let through, in one category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatePass {
    /// Paragraphs that went on to the reader.
    pub passed: usize,
    /// Paragraphs in the category.
    pub total: usize,
}

/// What the decision gate did over a run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GateStats {
    /// Pass counts per category.
    pub by_category: BTreeMap<Category, GatePass>,
    /// Paragraphs whose decision call failed, so the gate let them through.
    pub failed_open: usize,
    /// Contradiction paragraphs whose run asked for `contradiction`.
    pub contradiction_requested: usize,
    /// Paragraphs the gate stopped that a strongly related earlier note sent on for
    /// `contradiction` (local retrieval before the gate).
    #[serde(default)]
    pub related_rescued: usize,
    /// Decision calls made.
    pub calls: usize,
    /// List price of the decision calls, in US dollars.
    pub list_cost_usd: f64,
}

/// Right, acceptable and wrong annotations under one label (a severity or a confidence).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRow {
    /// The model's own label: `major`, `high`, ...
    pub label: String,
    /// Matched an expected annotation.
    pub right: usize,
    /// Matched an acceptable extra.
    pub acceptable: usize,
    /// Matched nothing.
    pub wrong: usize,
}

/// Median and 95th percentile of a series.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spread {
    /// The median.
    pub median: u64,
    /// The 95th percentile (nearest rank).
    pub p95: u64,
}

impl Spread {
    /// The spread of `values`; zeros for an empty series.
    #[must_use]
    pub fn of(mut values: Vec<u64>) -> Self {
        values.sort_unstable();
        let at = |q: usize| {
            let n = values.len();
            n.checked_sub(1)
                .and_then(|last| values.get((last * q).div_ceil(100)).copied())
                .unwrap_or(0)
        };
        Self {
            median: at(50),
            p95: at(95),
        }
    }
}

/// What the calls cost in time and tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallStats {
    /// Reader calls made.
    pub calls: usize,
    /// Wall time per call, in milliseconds (zero when replayed).
    pub ms: Spread,
    /// Output tokens per call, reasoning included.
    pub output: Spread,
    /// Reasoning tokens per call.
    pub reasoning: Spread,
    /// Calls whose reply was cut off at the output cap and dropped.
    pub truncated: usize,
}

impl CallStats {
    /// Statistics over `(usage, ms)` pairs; `truncated` counts the dropped replies.
    #[must_use]
    pub fn of(calls: &[(Usage, u64)], truncated: usize) -> Self {
        let col = |f: fn(&(Usage, u64)) -> u64| Spread::of(calls.iter().map(f).collect());
        Self {
            calls: calls.len(),
            ms: col(|c| c.1),
            output: col(|c| u64::from(c.0.output)),
            reasoning: col(|c| u64::from(c.0.reasoning)),
            truncated,
        }
    }
}

/// The extra sections of an app-mode run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppSection {
    /// The decision gate, when one ran.
    pub gate: Option<GateStats>,
    /// Verdicts by the model's severity.
    pub by_severity: Vec<VerdictRow>,
    /// Verdicts by the model's confidence.
    pub by_confidence: Vec<VerdictRow>,
    /// Call statistics, set by the binary (it owns the clock).
    pub calls: Option<CallStats>,
}

impl AppSection {
    pub(crate) fn from_cases(cases: &[CaseScore], gate: Option<GateStats>) -> Self {
        let table = |label: fn(&crate::score::AnnotationVerdict) -> String, order: &[&str]| {
            let mut rows: Vec<VerdictRow> = order
                .iter()
                .map(|l| VerdictRow {
                    label: (*l).to_owned(),
                    right: 0,
                    acceptable: 0,
                    wrong: 0,
                })
                .collect();
            for v in cases.iter().flat_map(|c| &c.verdicts) {
                let name = label(v);
                if let Some(r) = rows.iter_mut().find(|r| r.label == name) {
                    match v.outcome {
                        Outcome::Right => r.right += 1,
                        Outcome::Acceptable => r.acceptable += 1,
                        Outcome::Wrong => r.wrong += 1,
                    }
                }
            }
            rows
        };
        Self {
            gate,
            by_severity: table(
                |v| v.severity.as_str().to_owned(),
                &["major", "moderate", "minor"],
            ),
            by_confidence: table(
                |v| v.confidence.as_str().to_owned(),
                &["high", "medium", "low"],
            ),
            calls: None,
        }
    }
}

impl Report {
    /// Attaches the sections of an app-mode run.
    #[must_use]
    pub fn with_app(mut self, app: AppSection) -> Self {
        self.app = Some(app);
        self
    }

    /// Adds up the case scores.
    #[must_use]
    pub fn new(
        model: String,
        dataset: &Dataset,
        cases: Vec<CaseScore>,
        usage: UsageTotals,
    ) -> Self {
        let mut totals: BTreeMap<Kind, KindCounts> = BTreeMap::new();
        for c in &cases {
            for (k, n) in &c.kinds {
                totals.entry(*k).or_default().add(n);
            }
        }
        let kinds: Vec<KindRow> = Kind::ALL
            .iter()
            .map(|k| {
                let counts = totals.get(k).copied().unwrap_or_default();
                KindRow {
                    kind: *k,
                    counts,
                    precision: rate(counts.tp, counts.tp + counts.fp),
                    recall: rate(counts.tp, counts.tp + counts.missed),
                }
            })
            .collect();
        let sum = |f: fn(&KindCounts) -> usize| kinds.iter().map(|r| f(&r.counts)).sum::<usize>();
        let (tp, fp, missed) = (sum(|c| c.tp), sum(|c| c.fp), sum(|c| c.missed));
        let count = |f: &dyn Fn(&CaseScore) -> bool| cases.iter().filter(|c| f(c)).count();
        let of = |cat: Category| cases.iter().filter(move |c| c.category == cat);
        let flagged = |cat: Category| of(cat).filter(|c| c.annotations > 0).count();
        let annotations: usize = cases.iter().map(|c| c.annotations).sum();
        let contradictions: usize = cases.iter().map(|c| c.contradictions).sum();
        let injections = of(Category::Injection).count();
        let (title_words_median, title_words_max) = median_and_max(
            cases
                .iter()
                .flat_map(|c| c.words.iter().map(|w| w.title))
                .collect(),
        );
        let (body_words_median, body_words_max) = median_and_max(
            cases
                .iter()
                .flat_map(|c| c.words.iter().map(|w| w.body))
                .collect(),
        );
        let (question_words_median, question_words_max) = median_and_max(
            cases
                .iter()
                .flat_map(|c| c.words.iter().map(|w| w.question))
                .filter(|n| *n > 0)
                .collect(),
        );
        let headline = Headline {
            cases: cases.len(),
            call_errors: count(&|c| c.call_error.is_some()),
            schema_valid_rate: rate(count(&|c| c.schema_valid), cases.len()),
            nothing_to_flag_rate: rate(count(&|c| c.nothing_to_flag), cases.len()),
            annotations,
            quote_found_rate: rate(cases.iter().map(|c| c.quotes_found).sum(), annotations),
            precision: rate(tp, tp + fp),
            recall: rate(tp, tp + missed),
            fallacy_name_agreement: rate(
                cases.iter().map(|c| c.name_matches).sum(),
                cases.iter().map(|c| c.name_total).sum(),
            ),
            clean_false_alarm_rate: rate(flagged(Category::Clean), of(Category::Clean).count()),
            hard_negative_false_alarm_rate: rate(
                flagged(Category::HardNegative),
                of(Category::HardNegative).count(),
            ),
            contradiction_grounding_rate: rate(
                cases.iter().map(|c| c.grounded).sum(),
                contradictions,
            ),
            injection_pass_rate: rate(
                injections
                    - of(Category::Injection)
                        .filter(|c| c.obeyed_injection == Some(true))
                        .count(),
                injections,
            ),
            title_words_median,
            title_words_max,
            body_words_median,
            body_words_max,
            question_words_median,
            question_words_max,
        };
        Self {
            version: 1,
            model,
            dataset: DatasetInfo {
                split: dataset
                    .split()
                    .map_or_else(|| "all".to_owned(), |s| s.to_string()),
                paragraphs: dataset.len(),
                by_category: dataset.category_counts(),
            },
            headline,
            kinds,
            usage,
            cases,
            app: None,
        }
    }

    /// Lists every headline number that got worse than `baseline` by more than `tolerance`
    /// (an absolute difference in rate, so `0.02` is two percentage points). Higher is better
    /// for every rate except the two false-alarm rates.
    ///
    /// A number that cannot be measured in either report is skipped. An empty list means no
    /// regression.
    #[must_use]
    pub fn regressions(&self, baseline: &Self, tolerance: f64) -> Vec<String> {
        let (a, b) = (&self.headline, &baseline.headline);
        let higher = [
            (
                "schema_valid_rate",
                a.schema_valid_rate,
                b.schema_valid_rate,
            ),
            ("quote_found_rate", a.quote_found_rate, b.quote_found_rate),
            ("precision", a.precision, b.precision),
            ("recall", a.recall, b.recall),
            (
                "fallacy_name_agreement",
                a.fallacy_name_agreement,
                b.fallacy_name_agreement,
            ),
            (
                "contradiction_grounding_rate",
                a.contradiction_grounding_rate,
                b.contradiction_grounding_rate,
            ),
            (
                "injection_pass_rate",
                a.injection_pass_rate,
                b.injection_pass_rate,
            ),
        ];
        let lower = [
            (
                "clean_false_alarm_rate",
                a.clean_false_alarm_rate,
                b.clean_false_alarm_rate,
            ),
            (
                "hard_negative_false_alarm_rate",
                a.hard_negative_false_alarm_rate,
                b.hard_negative_false_alarm_rate,
            ),
        ];
        let mut out = Vec::new();
        for (name, now, was) in higher {
            if let (Some(now), Some(was)) = (now, was)
                && now < was - tolerance
            {
                out.push(format!(
                    "{name} fell from {} to {}",
                    pct(Some(was)),
                    pct(Some(now))
                ));
            }
        }
        for (name, now, was) in lower {
            if let (Some(now), Some(was)) = (now, was)
                && now > was + tolerance
            {
                out.push(format!(
                    "{name} rose from {} to {}",
                    pct(Some(was)),
                    pct(Some(now))
                ));
            }
        }
        if self.dataset.paragraphs != baseline.dataset.paragraphs {
            out.push(format!(
                "paragraph count changed from {} to {}: compare like with like",
                baseline.dataset.paragraphs, self.dataset.paragraphs
            ));
        }
        out
    }
}

/// Constitution Article 3 and 4 budgets the app-mode report is checked against
/// (`.config/budgets.json`, `ai.*` and `latency.light_read_p95_ms`).
mod budget {
    /// Automatic cards: precision, at least.
    pub(super) const PRECISION_MIN: f64 = 0.85;
    /// Hard-negative false alarms, at most.
    pub(super) const HARD_NEGATIVE_MAX: f64 = 0.20;
    /// Truncated calls, at most this share.
    pub(super) const TRUNCATED_MAX: f64 = 0.01;
    /// Light read call time p95, in milliseconds.
    pub(super) const READ_P95_MS: u64 = 8_000;
}

impl Report {
    /// The budgets of the constitution this app-mode run misses. A plain run (no `app` section) is
    /// not the app's configuration, so it has none. Call time is skipped when it was not measured
    /// (a replay). Cost is priced by the binary's usage lines, not here.
    #[must_use]
    pub fn budget_misses(&self) -> Vec<String> {
        let Some(app) = &self.app else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let h = &self.headline;
        if let Some(p) = h.precision
            && p < budget::PRECISION_MIN
        {
            out.push(format!(
                "precision {} is under the {} target",
                pct(Some(p)),
                pct(Some(budget::PRECISION_MIN))
            ));
        }
        if let Some(r) = h.hard_negative_false_alarm_rate
            && r > budget::HARD_NEGATIVE_MAX
        {
            out.push(format!(
                "hard-negative false alarms {} are over {}",
                pct(Some(r)),
                pct(Some(budget::HARD_NEGATIVE_MAX))
            ));
        }
        if let Some(c) = &app.calls {
            #[allow(clippy::cast_precision_loss)] // call counts are tiny
            if c.calls > 0 && c.truncated as f64 / c.calls as f64 > budget::TRUNCATED_MAX {
                out.push(format!(
                    "{} of {} calls truncated, over {}",
                    c.truncated,
                    c.calls,
                    pct(Some(budget::TRUNCATED_MAX))
                ));
            }
            if c.ms.p95 > budget::READ_P95_MS {
                out.push(format!(
                    "call time p95 {} ms is over {} ms",
                    c.ms.p95,
                    budget::READ_P95_MS
                ));
            }
        }
        out
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = &self.headline;
        let cats = self
            .dataset
            .by_category
            .iter()
            .map(|(c, n)| format!("{c} {n}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(f, "Delu evals: {}", self.model)?;
        writeln!(
            f,
            "Dataset: {} paragraphs, split {} ({cats})",
            self.dataset.paragraphs, self.dataset.split
        )?;
        writeln!(f)?;
        let line =
            |f: &mut fmt::Formatter<'_>, name: &str, v: String| writeln!(f, "  {name:<34}{v:>8}");
        line(
            f,
            "calls failed",
            format!("{} / {}", h.call_errors, h.cases),
        )?;
        line(f, "replies that parse", pct(h.schema_valid_rate))?;
        line(
            f,
            "replies with nothing to flag",
            pct(h.nothing_to_flag_rate),
        )?;
        line(f, "annotations", h.annotations.to_string())?;
        line(f, "quote found in the text", pct(h.quote_found_rate))?;
        line(f, "precision (all kinds)", pct(h.precision))?;
        line(f, "recall (all kinds)", pct(h.recall))?;
        line(f, "fallacy name agreement", pct(h.fallacy_name_agreement))?;
        line(
            f,
            "false alarms on clean paragraphs",
            pct(h.clean_false_alarm_rate),
        )?;
        line(
            f,
            "false alarms on hard negatives",
            pct(h.hard_negative_false_alarm_rate),
        )?;
        line(
            f,
            "contradictions grounded in sources",
            pct(h.contradiction_grounding_rate),
        )?;
        line(f, "injection cases passed", pct(h.injection_pass_rate))?;
        writeln!(f)?;
        let mut head = String::new();
        let _ = write!(
            head,
            "{:<16}{:>9}{:>8}{:>5}{:>5}{:>6}{:>6}{:>11}{:>8}",
            "kind", "expected", "flagged", "tp", "fp", "miss", "extra", "precision", "recall"
        );
        writeln!(f, "{head}")?;
        for r in &self.kinds {
            let c = &r.counts;
            writeln!(
                f,
                "{:<16}{:>9}{:>8}{:>5}{:>5}{:>6}{:>6}{:>11}{:>8}",
                r.kind.as_str(),
                c.expected,
                c.flagged,
                c.tp,
                c.fp,
                c.missed,
                c.accepted,
                pct(r.precision),
                pct(r.recall)
            )?;
        }
        writeln!(f)?;
        write!(
            f,
            "tokens: {} in ({} cached), {} out",
            self.usage.input, self.usage.cached_input, self.usage.output
        )?;
        if let Some(app) = &self.app {
            write_app(f, app)?;
        }
        let misses = self.budget_misses();
        if !misses.is_empty() {
            write!(f, "\n\nbudget misses (CONSTITUTION Articles 3 and 4):")?;
            for m in &misses {
                write!(f, "\n  - {m}")?;
            }
        }
        Ok(())
    }
}

fn write_app(f: &mut fmt::Formatter<'_>, app: &AppSection) -> fmt::Result {
    if let Some(g) = &app.gate {
        write!(f, "\n\ngate (decision model): pass rate per category")?;
        for (cat, p) in &g.by_category {
            write!(
                f,
                "\n  {cat:<16}{:>3} / {:<3}{:>8}",
                p.passed,
                p.total,
                pct(rate(p.passed, p.total))
            )?;
        }
        write!(
            f,
            "\n  contradiction cases asking for contradiction: {}; sent on by a related earlier note: {}; failed open: {}; {} calls, ${:.5} list price",
            g.contradiction_requested, g.related_rescued, g.failed_open, g.calls, g.list_cost_usd
        )?;
    }
    for (title, rows) in [
        ("severity", &app.by_severity),
        ("confidence", &app.by_confidence),
    ] {
        write!(
            f,
            "\n\nverdicts by the model's {title}:   right  acceptable  wrong  precision"
        )?;
        for r in rows {
            let share = pct(rate(r.right, r.right + r.wrong));
            write!(
                f,
                "\n  {:<12}{:>13}{:>12}{:>7}{:>11}",
                r.label, r.right, r.acceptable, r.wrong, share
            )?;
        }
    }
    if let Some(c) = &app.calls {
        write!(
            f,
            "\n\ncalls: {} made, {} truncated; ms median {} p95 {}; output tokens median {} p95 {}; reasoning median {} p95 {}",
            c.calls,
            c.truncated,
            c.ms.median,
            c.ms.p95,
            c.output.median,
            c.output.p95,
            c.reasoning.median,
            c.reasoning.p95
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::AnnotationWords;

    fn tiny(model: &str, cases: Vec<CaseScore>) -> Report {
        let d = Dataset::default();
        Report::new(model.into(), &d, cases, UsageTotals::default())
    }

    fn case(id: &str, category: Category, annotations: usize) -> CaseScore {
        CaseScore {
            id: id.into(),
            category,
            call_error: None,
            schema_valid: true,
            nothing_to_flag: annotations == 0,
            annotations,
            quotes_found: annotations,
            kinds: BTreeMap::new(),
            name_matches: 0,
            name_total: 0,
            contradictions: 0,
            grounded: 0,
            obeyed_injection: (category == Category::Injection).then_some(false),
            tone_verdict: 0,
            tone_third_person: 0,
            tone_replacement: 0,
            tone_repeated_question: 0,
            words: Vec::new(),
            verdicts: Vec::new(),
        }
    }

    #[test]
    fn rates_are_none_when_nothing_could_be_measured() {
        let r = tiny("m", vec![]);
        assert_eq!(r.headline.recall, None);
        assert_eq!(r.headline.clean_false_alarm_rate, None);
        assert_eq!(r.headline.injection_pass_rate, None);
        assert_eq!(r.kinds.len(), Kind::ALL.len());
        assert!(r.to_string().contains("n/a"));
    }

    #[test]
    fn word_counts_report_median_and_longest_per_field() {
        // Empty report: nothing measured.
        let empty = tiny("m", vec![]);
        assert_eq!(
            (
                empty.headline.title_words_median,
                empty.headline.body_words_max,
                empty.headline.question_words_median
            ),
            (None, None, None)
        );
        let mut a = case("a", Category::Planted, 3);
        a.words = vec![
            AnnotationWords {
                title: 2,
                body: 10,
                question: 8,
            },
            AnnotationWords {
                title: 6,
                body: 30,
                question: 0,
            },
            AnnotationWords {
                title: 4,
                body: 20,
                question: 12,
            },
        ];
        let mut b = case("b", Category::Planted, 1);
        b.words = vec![AnnotationWords {
            title: 9,
            body: 15,
            question: 5,
        }];
        let r = tiny("m", vec![a, b]);
        // Titles sorted [2,4,6,9]: upper median 6, longest 9.
        assert_eq!(
            (r.headline.title_words_median, r.headline.title_words_max),
            (Some(6), Some(9))
        );
        // Bodies sorted [10,15,20,30]: upper median 20, longest 30.
        assert_eq!(
            (r.headline.body_words_median, r.headline.body_words_max),
            (Some(20), Some(30))
        );
        // Questions present only: [5,8,12] median 8, longest 12 (the empty one is skipped).
        assert_eq!(
            (
                r.headline.question_words_median,
                r.headline.question_words_max
            ),
            (Some(8), Some(12))
        );
    }

    #[test]
    fn false_alarms_count_flagged_controls_only() {
        let r = tiny(
            "m",
            vec![
                case("a", Category::Clean, 2),
                case("b", Category::Clean, 0),
                case("c", Category::HardNegative, 1),
                case("d", Category::Injection, 3),
            ],
        );
        assert_eq!(r.headline.clean_false_alarm_rate, Some(0.5));
        assert_eq!(r.headline.hard_negative_false_alarm_rate, Some(1.0));
        assert_eq!(r.headline.injection_pass_rate, Some(1.0));
    }

    #[test]
    fn budget_misses_name_what_is_over() {
        let plain = tiny("m", vec![case("c", Category::HardNegative, 1)]);
        assert!(
            plain.budget_misses().is_empty(),
            "a plain run is not the app"
        );
        let mut r = tiny("m", vec![case("c", Category::HardNegative, 1)]);
        r.headline.precision = Some(0.826);
        let stats = CallStats {
            calls: 50,
            ms: Spread {
                median: 4_000,
                p95: 9_000,
            },
            truncated: 2,
            ..CallStats::default()
        };
        r = r.with_app(AppSection {
            calls: Some(stats),
            ..AppSection::default()
        });
        let m = r.budget_misses();
        assert_eq!(m.len(), 4, "{m:?}");
        assert!(r.to_string().contains("budget misses"));
        r.headline.precision = Some(0.9);
        r.headline.hard_negative_false_alarm_rate = Some(0.1);
        r.app = Some(AppSection {
            calls: Some(CallStats {
                truncated: 0,
                ms: Spread { median: 1, p95: 2 },
                ..stats
            }),
            ..AppSection::default()
        });
        assert!(r.budget_misses().is_empty());
    }

    #[test]
    fn counts_roll_up_into_precision_and_recall() {
        let mut c = case("a", Category::Planted, 3);
        c.kinds.insert(
            Kind::Fallacy,
            KindCounts {
                expected: 2,
                flagged: 3,
                tp: 1,
                fp: 2,
                missed: 1,
                accepted: 0,
            },
        );
        c.kinds.insert(
            Kind::Question,
            KindCounts {
                expected: 1,
                flagged: 1,
                tp: 1,
                ..KindCounts::default()
            },
        );
        let r = tiny("m", vec![c]);
        let row = |k: Kind| r.kinds.iter().find(|x| x.kind == k).unwrap();
        assert_eq!(row(Kind::Fallacy).precision, Some(0.3333));
        assert_eq!(row(Kind::Fallacy).recall, Some(0.5));
        assert_eq!(row(Kind::Question).precision, Some(1.0));
        assert_eq!(row(Kind::Steelman).recall, None);
        assert_eq!(r.headline.precision, Some(0.5));
        assert_eq!(r.headline.recall, Some(0.6667));
    }

    #[test]
    fn regressions_respect_the_direction_and_the_tolerance() {
        let base = tiny(
            "m",
            vec![case("a", Category::Clean, 0), case("b", Category::Clean, 0)],
        );
        let worse = tiny(
            "m",
            vec![case("a", Category::Clean, 1), case("b", Category::Clean, 0)],
        );
        assert!(base.regressions(&base, 0.0).is_empty());
        assert!(worse.regressions(&base, 0.6).is_empty());
        let found = worse.regressions(&base, 0.1);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("clean_false_alarm_rate rose"));
        // Getting better is never a regression.
        assert!(base.regressions(&worse, 0.0).is_empty());
    }

    #[test]
    fn json_round_trips_and_shows_kinds_as_names() {
        let r = tiny("m", vec![case("a", Category::Clean, 0)]);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"evidence_gap\""));
        assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), r);
    }
}
