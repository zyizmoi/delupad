//! Which model answers which job: the three tiers and the one place that maps them to models.
//!
//! Every AI call site in Delupad is an [`AiTask`]. Each task has a default [`ModelTier`], and the
//! user may override a task's tier ([`TierSettings`]). A provider then maps a tier to a model and a
//! reasoning effort ([`ProviderKind::tier_model`]). Only OpenCode Go has a tier map today (it
//! sells all three kinds of model under one key); every other provider keeps the one model the user
//! picked, with thinking off.
//!
//! | Tier | OpenCode Go model (no pick made) | Effort | Used for |
//! |---|---|---|---|
//! | [`ModelTier::Decision`] | `jev-1.14` (decision endpoint) | none, no tokens generated | "speak now?" gate, labels |
//! | [`ModelTier::Heavy`] | `subq-savant-1.4-free` | `high` | Check me, the whole note on request |
//! | [`ModelTier::Light`] | `subq-savant-1.4-free` | `high` | the automatic paragraph critique, Argue back, relation checks |
//!
//! The no-pick default is one model whatever the key (owner decision, 19 Dec 2026: Subq Savant
//! 1.4 Free, named by [`GO_DEFAULT_MODEL`]; it replaced `deepseek-v4.1-flash`, and with it the
//! second rule that used to name the free model for the built-in key only). The model the user
//! picked in Settings is the model the Heavy and Light tiers run, at the tier's effort (owner
//! decision, 15 Dec 2026): Heavy at `high`, Light at `low`, so a pick behaves as it did before the
//! default changed; only the free default reads at `high` on both. The Decision tier stays on Jev
//! (`docs/architecture/ai-tiers.md` §1). The one effort exception is a picked `hy4-flash` on
//! Light, which lists no `low` and runs at `high` (`wire_effort`). There is no automatic "deep" critique: the heavy tier runs only through
//! Check me.
//!
//! This crate never reads a key: which key a request uses is the app's business and decides no
//! model.

use serde::{Deserialize, Serialize};

use crate::client::{ProviderKind, Thinking};
use crate::schema::{Kind, Severity};

/// The decision model on OpenCode Go (Jev, "System One").
pub const GO_DECISION_MODEL: &str = "jev-1.14";
/// The paid DeepSeek model on OpenCode Go: a pick in Settings, and the one model a refused free
/// default retries on. Before 19 Dec 2026 it was the no-pick default of both read tiers.
pub const GO_DEEPSEEK_MODEL: &str = "deepseek-v4.1-flash";
/// The model the light tier used before 4 Dec 2026. Still priced and still known to
/// [`wire_effort`], so old cassettes and a settings override keep working.
pub const GO_HY4_MODEL: &str = "hy4-flash";
/// The model the Heavy and Light tiers run on OpenCode Go when no model was picked, whatever the
/// key (see [`ProviderKind::tier_model`]): `subq-savant-1.4-free`, on Go's live model list
/// (`GET /v1/models`, checked Dec 2026) at $0. (The built-in model before it,
/// `muse-ember-1.1-free`, was withdrawn by the provider with HTTP 410 and is no longer offered
/// anywhere in the app.)
pub const GO_DEFAULT_MODEL: &str = "subq-savant-1.4-free";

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierModel {
    /// The model id as the provider names it (owned: the user's pick is not `&'static`).
    pub model: String,
    /// The reasoning effort.
    pub thinking: Thinking,
    /// The lowest severity shown from an automatic run on this model ([`Severity::Minor`] shows
    /// everything). Models rate severity differently, so the cut-off is per model: changing it is
    /// a one-line edit of the tier's entry in [`ProviderKind::tier_model`]. Check me ignores it.
    pub min_severity_auto: Severity,
}

impl ProviderKind {
    /// The model this provider runs when the user has picked none: the ONE owner of "no pick
    /// means the default". [`ProviderKind::tier_model`] (what a read runs),
    /// [`ProviderConfig::validate`](crate::ProviderConfig::validate) (what a press accepts) and
    /// Settings' own label (`Provider::models`'s first row) all read it, so what Settings
    /// shows is what a read uses. `None` for a provider with no default: there an empty model
    /// is [`ConfigError::NoModel`](crate::ConfigError::NoModel).
    ///
    /// ```
    /// use delu_ai::{GO_DEFAULT_MODEL, ProviderKind};
    /// assert_eq!(ProviderKind::OpenCodeGo.default_model(), Some(GO_DEFAULT_MODEL));
    /// assert_eq!(ProviderKind::Ollama.default_model(), None);
    /// ```
    pub fn default_model(&self) -> Option<&'static str> {
        match self {
            Self::OpenCodeGo => Some(GO_DEFAULT_MODEL),
            Self::OpenCode => Some(crate::OPENCODE_DEFAULT_MODEL),
            _ => None,
        }
    }

    /// The model and effort this provider uses for `tier`, or `None` when the provider has no
    /// tier map (the user's one chosen model is used for everything, with thinking off).
    ///
    /// ```
    /// use delu_ai::{ModelTier, ProviderKind, Thinking};
    /// let heavy = ProviderKind::OpenCodeGo.tier_model(ModelTier::Heavy).unwrap();
    /// assert_eq!((heavy.model.as_str(), heavy.thinking), ("subq-savant-1.4-free", Thinking::High));
    /// let light = ProviderKind::OpenCodeGo.tier_model(ModelTier::Light).unwrap();
    /// assert_eq!((light.model.as_str(), light.thinking), ("subq-savant-1.4-free", Thinking::High));
    /// assert!(ProviderKind::Anthropic.tier_model(ModelTier::Heavy).is_none());
    /// ```
    pub fn tier_model(&self, tier: ModelTier) -> Option<TierModel> {
        // The tier map exists exactly where a default does (the two OpenCode providers).
        let default = self.default_model()?;
        if matches!(self, Self::OpenCode) {
            // One Console key: decision calls ride Jev; reads default to the free model.
            // The model the user picked stands in [`ProviderKind::tier_model_for`].
            return Some(match tier {
                ModelTier::Decision => TierModel {
                    model: GO_DECISION_MODEL.to_owned(),
                    thinking: Thinking::Off,
                    min_severity_auto: Severity::Minor,
                },
                ModelTier::Heavy | ModelTier::Light => TierModel {
                    model: default.to_owned(),
                    thinking: Thinking::High,
                    min_severity_auto: Severity::Minor,
                },
            });
        }
        Some(match tier {
            ModelTier::Decision => TierModel {
                model: GO_DECISION_MODEL.to_owned(),
                thinking: Thinking::Off,
                min_severity_auto: Severity::Minor,
            },
            ModelTier::Heavy => TierModel {
                model: default.to_owned(),
                thinking: Thinking::High,
                min_severity_auto: Severity::Minor,
            },
            ModelTier::Light => TierModel {
                model: default.to_owned(),
                thinking: Thinking::High,
                min_severity_auto: LIGHT_MIN_SEVERITY,
            },
        })
    }
}

impl ProviderKind {
    /// Like [`ProviderKind::tier_model`], but honouring the model the user picked in Settings. On
    /// OpenCode Go a picked model is the model every Heavy and Light call runs, at the tier's
    /// effort (Heavy `high`, Light `low`; `hy4-flash` on Light runs at `high`, the effort it
    /// lists). With no pick made,
    /// [`ProviderKind::tier_model`] stands: [`GO_DEFAULT_MODEL`] at `high` on Heavy and Light,
    /// whatever key the request uses. The Decision tier stays on Jev
    /// (`docs/architecture/ai-tiers.md` §1) whatever was picked, on either OpenCode provider.
    ///
    /// ```
    /// use delu_ai::{ModelTier, ProviderKind, Thinking};
    /// let k = ProviderKind::OpenCodeGo;
    /// let picked = k.tier_model_for(ModelTier::Light, "glm-5.2").unwrap();
    /// assert_eq!((picked.model.as_str(), picked.thinking), ("glm-5.2", Thinking::Low));
    /// let heavy = k.tier_model_for(ModelTier::Heavy, "glm-5.2").unwrap();
    /// assert_eq!((heavy.model.as_str(), heavy.thinking), ("glm-5.2", Thinking::High));
    /// let hy4 = k.tier_model_for(ModelTier::Light, "hy4-flash").unwrap();
    /// assert_eq!((hy4.model.as_str(), hy4.thinking), ("hy4-flash", Thinking::High));
    /// let default = k.tier_model_for(ModelTier::Light, "").unwrap();
    /// assert_eq!((default.model.as_str(), default.thinking), (delu_ai::GO_DEFAULT_MODEL, Thinking::High));
    /// let decision = k.tier_model_for(ModelTier::Decision, "glm-5.2").unwrap();
    /// assert_eq!(decision.model, "jev-1.14");
    /// ```
    pub fn tier_model_for(&self, tier: ModelTier, chosen: &str) -> Option<TierModel> {
        // OpenCode (one Console key): a picked read model stands as picked (`None` keeps
        // the caller's model), except a Go-plan-only pick, which may never read notes under
        // a user's own key (settings spec §4.3; the picker disables those rows, so this is
        // the stale-prefs guard) and falls back to the paid default the request then names.
        // Decision calls ride Jev.
        if matches!(self, Self::OpenCode) {
            if tier == ModelTier::Decision || chosen.is_empty() {
                return self.tier_model(tier);
            }
            if crate::opencode_go_only(chosen) {
                return Some(TierModel {
                    model: crate::OPENCODE_PAID_FALLBACK_MODEL.to_owned(),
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
        if tier == ModelTier::Decision {
            return Some(m);
        }
        if !chosen.is_empty() {
            chosen.clone_into(&mut m.model);
            // A pick runs at the tier's own effort, as it always did: Light low, Heavy high.
            // Only the free default reads at `high` on both tiers.
            m.thinking = match tier {
                ModelTier::Light if chosen == GO_HY4_MODEL => Thinking::High,
                ModelTier::Light => Thinking::Low,
                _ => Thinking::High,
            };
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

/// Output ceiling for the one raised retry of a manual Check me whose reply
/// truncated at the tier cap (1,024 visible + headroom, 7,168 at high). A
/// task-level budget exception to Article 3's per-run output cap: a reasoning
/// model can spend the whole cap thinking (Hy4 Flash used 9,893 reasoning
/// tokens of a 10,343-token whole-note answer, measured Dec 2026), and the
/// retry buys the answer the user asked for in one press. 16,384 covers the
/// observed worst case with margin; both attempts are billed and counted in
/// the returned usage, and the daily dollar cap still bounds the day's total.
pub const CHECK_ME_TRUNCATED_CEILING: u32 = 16_384;

/// Output ceiling for the one raised retry of an Argue back reply: the same
/// reasoning blowout on a smaller ask (200 visible + headroom).
pub const ARGUE_BACK_TRUNCATED_CEILING: u32 = 12_288;

/// The `reasoning_effort` value to send an OpenCode Go chat model for `thinking`, from the efforts
/// its live model list advertises (`GET /v1/models`, `capabilities.reasoning.effort`, checked
/// 4 Dec 2026 for deepseek and hy4): `deepseek-v4.1-flash` lists low, high,
/// max; `hy4-flash` lists none, high; the default model takes the full
/// minimal, low, medium, high, xhigh, max ladder. An effort the model does not list moves to the nearest listed one at or below it,
/// or the top one for `XHigh`: `xhigh` on `deepseek-v4.1-flash` goes out as `max` (the endpoint
/// also accepts a literal `xhigh`). `None` for `Thinking::Off`: send nothing.
///
/// ```
/// use delu_ai::{Thinking, wire_effort};
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::XHigh), Some("max"));
/// assert_eq!(wire_effort("deepseek-v4.1-flash", Thinking::Medium), Some("low"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::High), Some("high"));
/// assert_eq!(wire_effort("hy4-flash", Thinking::Low), Some("none"));
/// assert_eq!(wire_effort("subq-savant-1.4-free", Thinking::High), Some("high"));
/// assert_eq!(wire_effort("subq-savant-1.4-free", Thinking::XHigh), Some("max"));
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
        GO_DEEPSEEK_MODEL => &["low", "high", "max"],
        GO_HY4_MODEL => &["none", "high"],
        GO_DEFAULT_MODEL => &["minimal", "low", "medium", "high", "xhigh", "max"],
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
        // A picked paid model stands as picked (no tier override), on either key.
        assert!(
            k.tier_model_for(ModelTier::Light, "deepseek-v4.1-flash")
                .is_none()
        );
        assert!(
            k.tier_model_for(ModelTier::Heavy, "deepseek-v4.1-flash")
                .is_none()
        );
        // A Go-plan-only pick falls back to the paid default for reads.
        let go = k.tier_model_for(ModelTier::Light, "hy4-flash").unwrap();
        assert_eq!(go.model, "deepseek-v4.1-flash");
        // With no pick made, reads default to the free Console model; decisions ride Jev.
        let muse = k.tier_model_for(ModelTier::Heavy, "").unwrap();
        assert_eq!(
            (muse.model.as_str(), muse.thinking),
            (crate::OPENCODE_DEFAULT_MODEL, Thinking::High)
        );
        let decision = k.tier_model_for(ModelTier::Decision, "").unwrap();
        assert_eq!(decision.model, crate::jev::DEFAULT_MODEL);
    }

    #[test]
    fn a_picked_go_model_is_the_model_heavy_and_light_run_on() {
        let k = ProviderKind::OpenCodeGo;
        let light = k.tier_model_for(ModelTier::Light, "glm-5.2").unwrap();
        assert_eq!(
            (light.model.as_str(), light.thinking),
            ("glm-5.2", Thinking::Low)
        );
        let heavy = k.tier_model_for(ModelTier::Heavy, "glm-5.2").unwrap();
        assert_eq!(
            (heavy.model.as_str(), heavy.thinking),
            ("glm-5.2", Thinking::High)
        );
        // A picked deepseek keeps its old Light effort (Subq is only the no-pick default).
        let deepseek = k
            .tier_model_for(ModelTier::Light, GO_DEEPSEEK_MODEL)
            .unwrap();
        assert_eq!(
            (deepseek.model.as_str(), deepseek.thinking),
            (GO_DEEPSEEK_MODEL, Thinking::Low)
        );
        // hy4 on Light keeps its listed effort; on Heavy it is the pick too.
        let hy4_light = k.tier_model_for(ModelTier::Light, "hy4-flash").unwrap();
        assert_eq!(
            (hy4_light.model.as_str(), hy4_light.thinking),
            ("hy4-flash", Thinking::High)
        );
        let hy4_heavy = k.tier_model_for(ModelTier::Heavy, "hy4-flash").unwrap();
        assert_eq!(hy4_heavy.model, "hy4-flash");
        // Decision stays on Jev whatever was picked (ai-tiers.md §1).
        let decision = k.tier_model_for(ModelTier::Decision, "glm-5.2").unwrap();
        assert_eq!(decision.model, crate::jev::DEFAULT_MODEL);
        // Every other provider has no tier map: the caller's pick stands.
        for p in [
            ProviderKind::Anthropic,
            ProviderKind::OpenAi,
            ProviderKind::OpenRouter,
            ProviderKind::Ollama,
        ] {
            assert!(
                p.tier_model_for(ModelTier::Heavy, "some-picked-model")
                    .is_none(),
                "{p:?}"
            );
        }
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
    fn the_light_tier_is_subq_high_and_there_is_no_deep_automatic_task() {
        let light = ProviderKind::OpenCodeGo
            .tier_model(ModelTier::Light)
            .unwrap();
        assert_eq!(
            (light.model.as_str(), light.thinking),
            (GO_DEFAULT_MODEL, Thinking::High)
        );
        assert_eq!(AiTask::Critique.default_tier(), ModelTier::Light);
        assert_eq!(AiTask::ALL.len(), 9);
        assert_eq!(wire_effort(&light.model, light.thinking), Some("high"));
    }

    #[test]
    fn no_pick_runs_the_free_default_at_high_on_heavy_and_light_whatever_the_key() {
        let k = ProviderKind::OpenCodeGo;
        for tier in [ModelTier::Heavy, ModelTier::Light] {
            let m = k.tier_model_for(tier, "").unwrap();
            assert_eq!(
                (m.model.as_str(), m.thinking),
                (GO_DEFAULT_MODEL, Thinking::High),
                "{tier:?} with no pick"
            );
            assert_eq!(wire_effort(&m.model, m.thinking), Some("high"));
            // The table and the pick-aware call agree: there is one default.
            assert_eq!(k.tier_model(tier).unwrap(), m);
        }
        let decision = k.tier_model_for(ModelTier::Decision, "").unwrap();
        assert_eq!(decision.model, crate::jev::DEFAULT_MODEL);
        assert!(
            ProviderKind::Anthropic
                .tier_model_for(ModelTier::Heavy, "")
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
