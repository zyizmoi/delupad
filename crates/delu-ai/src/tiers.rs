//! Which model answers which job: the three tiers and the one place that maps them to models.
//!
//! Every AI call site in Delu Pad is an [`AiTask`]. Each task has a default [`ModelTier`], and the
//! user may override a task's tier ([`TierSettings`]). A provider then maps a tier to a model and a
//! reasoning effort ([`ProviderKind::tier_model`]). Only OpenCode Go has a tier map today (it
//! sells all three kinds of model under one key); every other provider keeps the one model the user
//! picked, with thinking off.
//!
//! | Tier | OpenCode Go model | Effort | Used for |
//! |---|---|---|---|
//! | [`ModelTier::Decision`] | `jev-1.14` (decision endpoint) | none, no tokens generated | "speak now?" gate, labels |
//! | [`ModelTier::Heavy`] | `deepseek-v4.1-flash` | `xhigh` (sent as `max`, see [`wire_effort`]) | fallacy, steelman and contradiction critiques, Check me |
//! | [`ModelTier::Light`] | `hy4-flash` | `high` | the paragraph critique, Argue back, relation checks |

use serde::{Deserialize, Serialize};

use crate::client::{ProviderKind, Thinking};

/// The decision model on OpenCode Go (Jev, "System One").
pub const GO_DECISION_MODEL: &str = "jev-1.14";
/// The heavy-thinking model on OpenCode Go.
pub const GO_HEAVY_MODEL: &str = "deepseek-v4.1-flash";
/// The light-to-medium model on OpenCode Go.
pub const GO_LIGHT_MODEL: &str = "hy4-flash";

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
    /// The automatic critique of a paragraph: counterpoint, assumption, evidence gap, question.
    Critique,
    /// The automatic critique when the gate asked for the strong tier: fallacy, steelman, contradiction.
    CritiqueDeep,
    /// "Check me": the whole note on request.
    CheckMe,
    /// "Argue back": one short reply to the author's answer on a card.
    ArgueBack,
    /// Relation checks between pairs of notes for the idea graph.
    RelationCheck,
    /// A short label or a classification (a yes/no or one choice, never prose).
    Label,
}

impl AiTask {
    /// Every task, in the order of the table in the docs.
    pub const ALL: [AiTask; 7] = [
        Self::Gate,
        Self::Critique,
        Self::CritiqueDeep,
        Self::CheckMe,
        Self::ArgueBack,
        Self::RelationCheck,
        Self::Label,
    ];

    /// The tier this task runs on unless the user overrides it.
    pub fn default_tier(self) -> ModelTier {
        match self {
            Self::Gate | Self::Label => ModelTier::Decision,
            Self::Critique | Self::ArgueBack | Self::RelationCheck => ModelTier::Light,
            Self::CritiqueDeep | Self::CheckMe => ModelTier::Heavy,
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

/// A model and the effort to ask of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TierModel {
    /// The model id as the provider names it.
    pub model: &'static str,
    /// The reasoning effort.
    pub thinking: Thinking,
}

impl ProviderKind {
    /// The model and effort this provider uses for `tier`, or `None` when the provider has no
    /// tier map (the user's one chosen model is used for everything, with thinking off).
    ///
    /// ```
    /// use delu_ai::{ModelTier, ProviderKind, Thinking};
    /// let heavy = ProviderKind::OpenCodeGo.tier_model(ModelTier::Heavy).unwrap();
    /// assert_eq!((heavy.model, heavy.thinking), ("deepseek-v4.1-flash", Thinking::XHigh));
    /// let light = ProviderKind::OpenCodeGo.tier_model(ModelTier::Light).unwrap();
    /// assert_eq!((light.model, light.thinking), ("hy4-flash", Thinking::High));
    /// assert!(ProviderKind::Anthropic.tier_model(ModelTier::Heavy).is_none());
    /// ```
    pub fn tier_model(&self, tier: ModelTier) -> Option<TierModel> {
        if !matches!(self, Self::OpenCodeGo) {
            return None;
        }
        Some(match tier {
            ModelTier::Decision => TierModel {
                model: GO_DECISION_MODEL,
                thinking: Thinking::Off,
            },
            ModelTier::Heavy => TierModel {
                model: GO_HEAVY_MODEL,
                thinking: Thinking::XHigh,
            },
            ModelTier::Light => TierModel {
                model: GO_LIGHT_MODEL,
                thinking: Thinking::High,
            },
        })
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
        Thinking::High => 4_096,
        _ => 8_192,
    }
}

/// The `reasoning_effort` value to send an OpenCode Go chat model for `thinking`, from the efforts
/// its live model list advertises (`GET /v1/models`, `capabilities.reasoning.effort`, checked
/// 4 Dec 2026): `deepseek-v4.1-flash` lists low, high, max; `hy4-flash` lists none, high. An effort the
/// model does not list moves to the nearest listed one at or below it, or the top one for `XHigh`:
/// `xhigh` on `deepseek-v4.1-flash` goes out as `max` (the endpoint also accepts a literal `xhigh`).
/// `None` for `Thinking::Off`: send nothing.
///
/// ```
/// use delu_ai::{Thinking, wire_effort};
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::XHigh), Some("max"));
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::Medium), Some("low"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::High), Some("high"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::Low), Some("none"));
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
        GO_LIGHT_MODEL => &["none", "high"],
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
}
