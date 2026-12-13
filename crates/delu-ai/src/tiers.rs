//! Which model answers which job: the three tiers and the one place that maps them to models.
//!
//! Every AI call site in Delupad is an [`AiTask`]. Each task has a default [`ModelTier`], and the
//! user may override a task's tier ([`TierSettings`]). A provider then maps a tier to a model and a
//! reasoning effort ([`ProviderKind::tier_model`]). Only OpenCode Go has a tier map today (it
//! sells all three kinds of model under one key); every other provider keeps the one model the user
//! picked, with thinking off.
//!
//! | Tier | OpenCode Go model | Effort | Used for |
//! |---|---|---|---|
//! | [`ModelTier::Decision`] | `jev-1.14` (decision endpoint) | none, no tokens generated | "speak now?" gate, labels |
//! | [`ModelTier::Heavy`] | `deepseek-v4.1-flash` | `high` | Check me, the whole note on request |
//! | [`ModelTier::Light`] | `deepseek-v4.1-flash` | `low` | the automatic paragraph critique, Argue back, relation checks |
//!
//! The light tier moved from `hy4-flash` at `high` to `deepseek-v4.1-flash` at `low` on 4 Dec
//! 2026 (owner decision, from the eval numbers in `docs/plans/ai-quality-latency.md`): about twice
//! as fast, half the cost, and fewer truncated replies. There is no automatic "deep" critique: the
//! heavy tier runs only through Check me.

//! When a request runs on the built-in key the owner allowed to be embedded in alpha builds (the
//! dev keychain in a debug build, a personal build's baked key, or the dev proxy's keychain key),
//! the Heavy and Light tiers instead run `muse-ember-1.1-free` at `high` (owner decision, 13 Dec 2026); the Decision tier
//! stays on Jev. A request on the author's own OpenCode Go key keeps the table above.
//! [`ProviderKind::tier_model_for`] takes that fact as its `builtin_key` argument; this crate never
//! reads a key itself.

use serde::{Deserialize, Serialize};

use crate::client::{ProviderKind, Thinking};
use crate::schema::{Kind, Severity};

/// The decision model on OpenCode Go (Jev, "System One").
pub const GO_DECISION_MODEL: &str = "jev-1.14";
/// The heavy-thinking model on OpenCode Go.
pub const GO_HEAVY_MODEL: &str = "deepseek-v4.1-flash";
/// The light model on OpenCode Go (the same model as the heavy tier, at a lower effort, so the two
/// share one cache prefix family).
pub const GO_LIGHT_MODEL: &str = GO_HEAVY_MODEL;
/// The model the light tier used before 4 Dec 2026. Still priced and still known to
/// [`wire_effort`], so old cassettes and a settings override keep working.
pub const GO_HY4_MODEL: &str = "hy4-flash";
/// The model the Heavy and Light tiers run on OpenCode Go when the request uses the built-in key
/// (see [`ProviderKind::tier_model_for`]): Muse Ember 1.1, listed by `GET /v1/models` (checked
/// 13 Dec 2026) as `muse-ember-1.1-free` (canonical `meta/muse-ember-1.1`), efforts minimal, low,
/// medium, high, xhigh and max, currently free, and offered only over the Responses API.
pub const GO_BUILTIN_KEY_MODEL: &str = "muse-ember-1.1-free";

/// How much model a job gets.
///
/// ```
/// use delu_ai::ModelTier;
/// assert!(ModelTier::Light < ModelTier::Heavy);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ModelTier {
    /// A decision model: typed yes/no and choice answers in one forward pass, no generated text.
    Decision,
    /// Light to medium thinking, fast and cheap.
    Light,
    /// Heavy thinking: the slowest and dearest tier, used only where a wrong answer is costly.
    Heavy,
}

/// Every place the app asks a model something.
///
/// ```
/// use delu_ai::{AiTask, ModelTier};
/// assert_eq!(AiTask::Gate.default_tier(), ModelTier::Decision);
/// assert_eq!(AiTask::CheckMe.default_tier(), ModelTier::Heavy);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AiTask {
    /// "Should the reader speak about this paragraph, and about what?" (the gate).
    Gate,
    /// The automatic critique of a paragraph (never steelman, never a "deep" tier).
    Critique,
    /// "Check me": the whole note on request.
    CheckMe,
    /// "Argue back": one short reply to the author's answer on a card.
    ArgueBack,
    /// Relation checks between pairs of notes for the idea graph.
    RelationCheck,
    /// A short label or a classification (a yes/no or one choice, never prose).
    Label,
    /// Voice capture: which note a voice note belongs to (a choice among the app's options).
    Route,
    /// Voice capture: which spot in the chosen note (a choice among the app's options).
    Place,
    /// Voice capture: a proposed title for a new note, made of the user's own words.
    Title,
}

impl AiTask {
    /// Every task, in the order of the table in the docs.
    pub const ALL: [AiTask; 9] = [
        Self::Gate,
        Self::Critique,
        Self::CheckMe,
        Self::ArgueBack,
        Self::RelationCheck,
        Self::Label,
        Self::Route,
        Self::Place,
        Self::Title,
    ];

    /// The tier this task runs on unless the user overrides it.
    pub fn default_tier(self) -> ModelTier {
        match self {
            Self::Gate | Self::Label | Self::Route | Self::Place => ModelTier::Decision,
            Self::Critique | Self::ArgueBack | Self::RelationCheck | Self::Title => {
                ModelTier::Light
            }
            Self::CheckMe => ModelTier::Heavy,
        }
    }
}

/// Per-task tier overrides (settings). The default holds none: every task uses its default tier.
///
/// ```
/// use delu_ai::{AiTask, ModelTier, TierSettings};
/// let mut s = TierSettings::default();
/// assert_eq!(s.tier(AiTask::ArgueBack), ModelTier::Light);
/// s.set(AiTask::ArgueBack, ModelTier::Heavy);
/// assert_eq!(s.tier(AiTask::ArgueBack), ModelTier::Heavy);
/// s.set(AiTask::ArgueBack, AiTask::ArgueBack.default_tier());
/// assert_eq!(s, TierSettings::default());
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierSettings {
    overrides: Vec<(AiTask, ModelTier)>,
}

impl TierSettings {
    /// The tier for `task`.
    pub fn tier(&self, task: AiTask) -> ModelTier {
        self.overrides
            .iter()
            .find(|(t, _)| *t == task)
            .map_or_else(|| task.default_tier(), |(_, tier)| *tier)
    }

    /// Overrides the tier of `task`. Setting the default removes the override.
    pub fn set(&mut self, task: AiTask, tier: ModelTier) {
        self.overrides.retain(|(t, _)| *t != task);
        if tier != task.default_tier() {
            self.overrides.push((task, tier));
        }
    }
}

/// The severity cut-off of the light tier's model on automatic runs: the one number to change.
const LIGHT_MIN_SEVERITY: Severity = Severity::Minor;

/// The kinds a local-tier model may raise (BRIEF §5.6 tier 1: questions, assumptions,
/// evidence gaps, ambiguity only). Small local models name fallacies close to chance, so a
/// local run never names one: the prompt asks only for these kinds and a reply in any other
/// kind is dropped, never relabelled.
pub const LOCAL_TIER_KINDS: [Kind; 4] = [
    Kind::Question,
    Kind::Assumption,
    Kind::EvidenceGap,
    Kind::Ambiguity,
];

/// A model and the effort to ask of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TierModel {
    /// The model id as the provider names it.
    pub model: &'static str,
    /// The reasoning effort.
    pub thinking: Thinking,
    /// The lowest severity shown from an automatic run on this model ([`Severity::Minor`] shows
    /// everything). Models rate severity differently, so the cut-off is per model: changing it is
    /// a one-line edit of the tier's entry in [`ProviderKind::tier_model`]. Check me ignores it.
    pub min_severity_auto: Severity,
}

impl ProviderKind {
    /// The model and effort this provider uses for `tier`, or `None` when the provider has no
    /// tier map (the user's one chosen model is used for everything, with thinking off).
    ///
    /// ```
    /// use delu_ai::{ModelTier, ProviderKind, Thinking};
    /// let heavy = ProviderKind::OpenCodeGo.tier_model(ModelTier::Heavy).unwrap();
    /// assert_eq!((heavy.model, heavy.thinking), ("deepseek-v4.1-flash", Thinking::High));
    /// let light = ProviderKind::OpenCodeGo.tier_model(ModelTier::Light).unwrap();
    /// assert_eq!((light.model, light.thinking), ("deepseek-v4.1-flash", Thinking::Low));
    /// assert!(ProviderKind::Anthropic.tier_model(ModelTier::Heavy).is_none());
    /// ```
    pub fn tier_model(&self, tier: ModelTier) -> Option<TierModel> {
        if matches!(self, Self::OpenCode) {
            // One Console key: decision calls ride Jev; reads default to the free model
            // this layer names statically. The model the user picked stands in
            // [`ProviderKind::tier_model_for`] (a picked id is not `&'static`).
            return Some(match tier {
                ModelTier::Decision => TierModel {
                    model: GO_DECISION_MODEL,
                    thinking: Thinking::Off,
                    min_severity_auto: Severity::Minor,
                },
                ModelTier::Heavy | ModelTier::Light => TierModel {
                    model: crate::OPENCODE_DEFAULT_MODEL,
                    thinking: Thinking::High,
                    min_severity_auto: Severity::Minor,
                },
            });
        }
        if !matches!(self, Self::OpenCodeGo) {
            return None;
        }
        Some(match tier {
            ModelTier::Decision => TierModel {
                model: GO_DECISION_MODEL,
                thinking: Thinking::Off,
                min_severity_auto: Severity::Minor,
            },
            ModelTier::Heavy => TierModel {
                model: GO_HEAVY_MODEL,
                thinking: Thinking::High,
                min_severity_auto: Severity::Minor,
            },
            ModelTier::Light => TierModel {
                model: GO_LIGHT_MODEL,
                thinking: Thinking::Low,
                min_severity_auto: LIGHT_MIN_SEVERITY,
            },
        })
    }
}

impl ProviderKind {
    /// Like [`ProviderKind::tier_model`], but honouring the model the user picked in Settings and
    /// whether the request runs on the built-in key. The only choice that matters today is the
    /// light tier on OpenCode Go: `hy4-flash` (at `high`, as before 4 Dec 2026) instead of the
    /// default `deepseek-v4.1-flash`. With `builtin_key` the Heavy and Light tiers run
    /// [`GO_BUILTIN_KEY_MODEL`] at `high` instead (a picked light model included); the decision
    /// tier and every other provider follow [`ProviderKind::tier_model`].
    ///
    /// ```
    /// use delu_ai::{ModelTier, ProviderKind, Thinking};
    /// let k = ProviderKind::OpenCodeGo;
    /// let light = k.tier_model_for(ModelTier::Light, "hy4-flash", false).unwrap();
    /// assert_eq!((light.model, light.thinking), ("hy4-flash", Thinking::High));
    /// let heavy = k.tier_model_for(ModelTier::Heavy, "hy4-flash", false).unwrap();
    /// assert_eq!(heavy.model, "deepseek-v4.1-flash");
    /// assert_eq!(k.tier_model_for(ModelTier::Light, "", false).unwrap().model, "deepseek-v4.1-flash");
    /// let muse = k.tier_model_for(ModelTier::Light, "hy4-flash", true).unwrap();
    /// assert_eq!((muse.model, muse.thinking), ("muse-ember-1.1-free", Thinking::High));
    /// let decision = k.tier_model_for(ModelTier::Decision, "", true).unwrap();
    /// assert_eq!(decision.model, "jev-1.14");
    /// ```
    pub fn tier_model_for(
        &self,
        tier: ModelTier,
        chosen: &str,
        builtin_key: bool,
    ) -> Option<TierModel> {
        // OpenCode (one Console key): a picked read model stands as picked (`None` keeps
        // the caller's model), except the built-in alpha key, which always runs the free
        // Ember model at high, and a Go-plan-only pick, which may never read notes under
        // a user's own key and falls back to the paid default. Decision calls ride Jev.
        if matches!(self, Self::OpenCode) {
            if tier == ModelTier::Decision || builtin_key || chosen.is_empty() {
                return self.tier_model(tier);
            }
            if crate::opencode_go_only(chosen) {
                return Some(TierModel {
                    model: crate::OPENCODE_PAID_FALLBACK_MODEL,
                    thinking: if tier == ModelTier::Heavy {
                        Thinking::High
                    } else {
                        Thinking::Low
                    },
                    min_severity_auto: Severity::Minor,
                });
            }
            return None;
        }
        let mut m = self.tier_model(tier)?;
        if builtin_key && tier != ModelTier::Decision {
            m.model = GO_BUILTIN_KEY_MODEL;
            m.thinking = Thinking::High;
        } else if tier == ModelTier::Light && chosen == GO_HY4_MODEL {
            m.model = GO_HY4_MODEL;
            m.thinking = Thinking::High;
        }
        Some(m)
    }
}

/// Extra output tokens a reasoning request needs on top of its visible answer: thinking counts
/// against the output cap, and a reply cut off before the answer is dropped (`LlmError::Truncated`).
///
/// ```
/// use delu_ai::{Thinking, thinking_headroom};
/// assert_eq!(thinking_headroom(Thinking::Off), 0);
/// assert!(thinking_headroom(Thinking::XHigh) > thinking_headroom(Thinking::High));
/// ```
pub fn thinking_headroom(t: Thinking) -> u32 {
    match t {
        Thinking::Off => 0,
        Thinking::Low | Thinking::Medium => 1_024,
        Thinking::High => 6_144,
        _ => 8_192,
    }
}

/// The `reasoning_effort` value to send an OpenCode Go chat model for `thinking`, from the efforts
/// its live model list advertises (`GET /v1/models`, `capabilities.reasoning.effort`, checked
/// 4 Dec 2026 for deepseek and hy4, 13 Dec 2026 for muse): `deepseek-v4.1-flash` lists low, high,
/// max; `hy4-flash` lists none, high; `muse-ember-1.1-free` lists minimal, low, medium, high,
/// xhigh, max. An effort the model does not list moves to the nearest listed one at or below it,
/// or the top one for `XHigh`: `xhigh` on `deepseek-v4.1-flash` goes out as `max` (the endpoint
/// also accepts a literal `xhigh`). `None` for `Thinking::Off`: send nothing.
///
/// ```
/// use delu_ai::{Thinking, wire_effort};
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::XHigh), Some("max"));
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::Medium), Some("low"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::High), Some("high"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::Low), Some("none"));
/// assert_eq!(wire_effort("muse-ember-1.1-free", Thinking::High), Some("high"));
/// assert_eq!(wire_effort("muse-ember-1.1-free", Thinking::XHigh), Some("max"));
/// assert_eq!(wire_effort("other", Thinking::XHigh), Some("xhigh"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::Off), None);
/// ```
pub fn wire_effort(model: &str, thinking: Thinking) -> Option<&'static str> {
    let ladder: [(Thinking, &str); 4] = [
        (Thinking::Low, "low"),
        (Thinking::Medium, "medium"),
        (Thinking::High, "high"),
        (Thinking::XHigh, "xhigh"),
    ];
    if thinking == Thinking::Off {
        return None;
    }
    let listed: &[&str] = match model {
        GO_HEAVY_MODEL => &["low", "high", "max"],
        GO_HY4_MODEL => &["none", "high"],
        GO_BUILTIN_KEY_MODEL => &["minimal", "low", "medium", "high", "xhigh", "max"],
        _ => return ladder.iter().find(|(t, _)| *t == thinking).map(|(_, n)| *n),
    };
    let wanted = ladder.iter().position(|(t, _)| *t == thinking)?;
    // The nearest listed effort at or below the wanted one; XHigh takes the top of the list.
    if thinking == Thinking::XHigh {
        return listed.last().copied();
    }
    ladder[..=wanted]
        .iter()
        .rev()
        .find_map(|(_, n)| listed.iter().find(|l| *l == n).copied())
        .or_else(|| listed.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_has_a_tier_and_overrides_round_trip() {
        for t in AiTask::ALL {
            let mut s = TierSettings::default();
            s.set(t, ModelTier::Heavy);
            assert_eq!(s.tier(t), ModelTier::Heavy);
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<TierSettings>(&j).unwrap(), s);
        }
    }

    #[test]
    fn only_opencode_go_has_a_map() {
        for p in [
            ProviderKind::Anthropic,
            ProviderKind::OpenAi,
            ProviderKind::Ollama,
        ] {
            assert!(p.tier_model(ModelTier::Light).is_none());
        }
        let d = ProviderKind::OpenCodeGo
            .tier_model(ModelTier::Decision)
            .unwrap();
        assert_eq!(d.model, crate::jev::DEFAULT_MODEL);
    }

    #[test]
    fn opencode_picked_model_stands_and_go_only_never_reads() {
        let k = ProviderKind::OpenCode;
        // A picked paid model stands as picked (no tier override).
        assert!(
            k.tier_model_for(ModelTier::Light, "deepseek-v4.1-flash", false)
                .is_none()
        );
        // A Go-plan-only pick falls back to the paid default for reads.
        let go = k
            .tier_model_for(ModelTier::Light, "hy4-flash", false)
            .unwrap();
        assert_eq!(go.model, "deepseek-v4.1-flash");
        // The built-in alpha key always runs Ember at high; decisions ride Jev.
        let muse = k
            .tier_model_for(ModelTier::Heavy, "deepseek-v4.1-flash", true)
            .unwrap();
        assert_eq!(
            (muse.model, muse.thinking),
            ("muse-ember-1.1-free", Thinking::High)
        );
        let decision = k.tier_model_for(ModelTier::Decision, "", false).unwrap();
        assert_eq!(decision.model, crate::jev::DEFAULT_MODEL);
    }

    #[test]
    fn effort_follows_the_listed_efforts() {
        assert_eq!(
            wire_effort("deepseek-v4.1-flash", Thinking::High),
            Some("high")
        );
        assert_eq!(
            wire_effort("deepseek-v4.1-flash", Thinking::Low),
            Some("low")
        );
        assert_eq!(wire_effort("hy4-flash", Thinking::XHigh), Some("high"));
        assert_eq!(wire_effort("hy4-flash", Thinking::Medium), Some("none"));
    }

    #[test]
    fn the_light_tier_is_deepseek_low_and_there_is_no_deep_automatic_task() {
        let light = ProviderKind::OpenCodeGo
            .tier_model(ModelTier::Light)
            .unwrap();
        assert_eq!(
            (light.model, light.thinking),
            (GO_LIGHT_MODEL, Thinking::Low)
        );
        assert_eq!(AiTask::Critique.default_tier(), ModelTier::Light);
        assert_eq!(AiTask::ALL.len(), 9);
        assert_eq!(wire_effort(light.model, light.thinking), Some("low"));
    }

    #[test]
    fn the_builtin_key_runs_heavy_and_light_on_muse_at_high_and_own_key_keeps_deepseek() {
        let k = ProviderKind::OpenCodeGo;
        for tier in [ModelTier::Heavy, ModelTier::Light] {
            let muse = k.tier_model_for(tier, "hy4-flash", true).unwrap();
            assert_eq!(
                (muse.model, muse.thinking),
                (GO_BUILTIN_KEY_MODEL, Thinking::High),
                "{tier:?} on the built-in key"
            );
            assert_eq!(wire_effort(muse.model, muse.thinking), Some("high"));
        }
        let decision = k.tier_model_for(ModelTier::Decision, "", true).unwrap();
        assert_eq!(decision.model, crate::jev::DEFAULT_MODEL);
        // The shipped mapping (no built-in key) is unchanged.
        let heavy = k.tier_model_for(ModelTier::Heavy, "", false).unwrap();
        assert_eq!(
            (heavy.model, heavy.thinking),
            (GO_HEAVY_MODEL, Thinking::High)
        );
        let light = k.tier_model_for(ModelTier::Light, "", false).unwrap();
        assert_eq!(
            (light.model, light.thinking),
            (GO_LIGHT_MODEL, Thinking::Low)
        );
        assert!(
            ProviderKind::Anthropic
                .tier_model_for(ModelTier::Heavy, "", true)
                .is_none()
        );
    }

    #[test]
    fn every_model_has_a_severity_cutoff_and_check_me_shows_everything() {
        for tier in [ModelTier::Decision, ModelTier::Light, ModelTier::Heavy] {
            let m = ProviderKind::OpenCodeGo.tier_model(tier).unwrap();
            assert!(m.min_severity_auto <= Severity::Major);
        }
        let heavy = ProviderKind::OpenCodeGo
            .tier_model(ModelTier::Heavy)
            .unwrap();
        assert_eq!(heavy.min_severity_auto, Severity::Minor);
    }

    #[test]
    fn thinking_headroom_leaves_room_for_the_answer() {
        assert_eq!(thinking_headroom(Thinking::Low), 1_024);
        assert_eq!(thinking_headroom(Thinking::High), 6_144);
        assert_eq!(thinking_headroom(Thinking::XHigh), 8_192);
    }
}
