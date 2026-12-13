//! OpenCode (one Console key): the bundled model notes the picker reads beside each model.
//!
//! One option in Settings, one `oc_sk_…` key. Delupad reads the key's model list
//! (`https://opencode.ai/inference/v1/models`, plus the Go list); until a fetch lands, the
//! bundled rows here are the picker. The facts are OpenCode's published ones, checked
//! 13 Dec 2026 (`docs/research/provider-terms.md` §4–§5, §8; spec §4.3): most Console
//! models are zero-retention and not trained on, with published exceptions the table
//! names. Listing is never entitlement (§5): a free model beside a paid key can still
//! answer that this key cannot use it, and the picker carries the Not available state
//! for that answer. Models that train on your content are hidden outright (owner
//! decision, 13 Dec 2026): they never appear as picker rows.

/// The default read model when an OpenCode Console key first connects.
pub const OPENCODE_DEFAULT_MODEL: &str = "muse-ember-1.1-free";
/// The second free model always offered beside the paid ones.
pub const OPENCODE_FREE_FLASH_MODEL: &str = "deepseek-v4.1-flash-free";
/// The paid fallback the Not available state offers in one press.
pub const OPENCODE_PAID_FALLBACK_MODEL: &str = "deepseek-v4.1-flash";

/// What the model picker says beside an OpenCode model, from the bundled privacy table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenCodeModel {
    /// The model id as OpenCode names it.
    pub id: &'static str,
    /// A name for people.
    pub name: &'static str,
    /// The short terms line beside the row (empty when OpenCode publishes none here).
    pub tag: &'static str,
    /// True when the model trains on, or is used to improve itself from, what you send:
    /// hidden from the picker altogether.
    pub trains_on_content: bool,
    /// True when the model rides only a Go plan: under a user's own key it may serve
    /// decision calls only, never note reads.
    pub go_only: bool,
}

/// The bundled known models. The two free models' tags are pinned verbatim from
/// OpenCode's Console models page (spec §4.3); paid rows carry the same style from the
/// published default (zero retention, no training) with named exceptions hidden.
pub const OPENCODE_MODELS: &[OpenCodeModel] = &[
    OpenCodeModel {
        id: OPENCODE_DEFAULT_MODEL,
        name: "Muse Ember 1.1 Free",
        tag: "Free for a limited time \u{b7} No training \u{b7} Retained 30 days \u{b7} Some regions \u{b7} Daily limit",
        trains_on_content: false,
        go_only: false,
    },
    OpenCodeModel {
        id: OPENCODE_FREE_FLASH_MODEL,
        name: "DeepSeek V4.1 Flash Free",
        tag: "Free for a limited time \u{b7} Zero retention \u{b7} No training",
        trains_on_content: false,
        go_only: false,
    },
    OpenCodeModel {
        id: OPENCODE_PAID_FALLBACK_MODEL,
        name: "DeepSeek V4.1 Flash",
        tag: "Paid \u{b7} No training \u{b7} Zero retention",
        trains_on_content: false,
        go_only: false,
    },
    OpenCodeModel {
        id: "deepseek-v4-pro",
        name: "DeepSeek V4 Pro",
        tag: "Paid \u{b7} No training \u{b7} Zero retention",
        trains_on_content: false,
        go_only: false,
    },
    OpenCodeModel {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        tag: "Paid \u{b7} No training \u{b7} Zero retention",
        trains_on_content: false,
        go_only: false,
    },
    OpenCodeModel {
        id: "hy4-flash",
        name: "Hy4 Flash",
        tag: "Decision calls only",
        trains_on_content: false,
        go_only: true,
    },
    // Published exceptions: data may be used to improve the model. Hidden, never listed.
    OpenCodeModel {
        id: "big-pickle",
        name: "Big Pickle",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
    OpenCodeModel {
        id: "iceman-free",
        name: "Iceman Free",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
    OpenCodeModel {
        id: "tidepool-alpha-free",
        name: "Tidepool Alpha Free",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
    OpenCodeModel {
        id: "flint-1.1-free",
        name: "Flint 1.1 Free",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
    OpenCodeModel {
        id: "nemotron-3.5-lightning-free",
        name: "Nemotron 3.5 Lightning Free",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
    OpenCodeModel {
        id: "nemotron-3.5-super-vl-free",
        name: "Nemotron 3.5 Super VL Free",
        tag: "Trains on your content",
        trains_on_content: true,
        go_only: false,
    },
];

/// The bundled note for `id`, when the table knows it.
#[must_use]
pub fn opencode_model(id: &str) -> Option<&'static OpenCodeModel> {
    OPENCODE_MODELS.iter().find(|m| m.id == id)
}

/// True when `id` is a bundled model that trains on your content (hidden from the picker).
#[must_use]
pub fn opencode_trains_on_content(id: &str) -> bool {
    opencode_model(id).is_some_and(|m| m.trains_on_content)
}

/// True when `id` rides only a Go plan in the bundled table.
#[must_use]
pub fn opencode_go_only(id: &str) -> bool {
    opencode_model(id).is_some_and(|m| m.go_only)
}

/// One row of the OpenCode model picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenCodePickerRow {
    /// The model id.
    pub id: String,
    /// A name for people (the id itself when the table has no name).
    pub name: String,
    /// The terms line beside the row; "Decision calls only" for Go-plan chat models,
    /// "Terms not checked" for a model the bundled table does not know.
    pub tag: String,
    /// True when the model rides only a Go plan: it cannot be picked for reads.
    pub go_only: bool,
    /// True for the two free-tier models.
    pub free: bool,
}
/// The picker rows for a saved key: the two free models first (always offered), then the
/// paid models the key's Console list returned, then any Go-plan chat models the Go list
/// carried that the Console list did not. Trains-on-content models are absent. With no
/// fetch yet (`console` and `go` empty), the bundled known models stand in.
///
/// ```
/// use delu_ai::opencode_picker_rows;
/// let rows = opencode_picker_rows(&["deepseek-v4.1-flash".into()], &["hy4-flash".into()]);
/// assert_eq!(rows[0].id, "muse-ember-1.1-free");
/// assert!(rows.iter().all(|r| r.id != "big-pickle"));
/// let go = rows.iter().find(|r| r.id == "hy4-flash").unwrap();
/// assert!(go.go_only);
/// assert_eq!(go.tag, "Decision calls only");
/// ```
#[must_use]
pub fn opencode_picker_rows(console: &[String], go: &[String]) -> Vec<OpenCodePickerRow> {
    let mut rows: Vec<OpenCodePickerRow> = Vec::new();
    let mut push = |id: &str, go_only: bool| {
        if id.is_empty() || opencode_trains_on_content(id) {
            return;
        }
        if rows.iter().any(|r| r.id == id) {
            return;
        }
        let known = opencode_model(id);
        let bundled_go_only = known.is_some_and(|m| m.go_only);
        let effective_go_only = go_only || bundled_go_only;
        let name = known.map_or_else(|| id.to_owned(), |m| m.name.to_owned());
        let tag = if effective_go_only {
            "Decision calls only".to_owned()
        } else {
            // Fail closed on unknown ids (review M3): a model OpenCode adds later
            // could train on your content, so an untagged row must never read as
            // checked. The bundled table is the only source of a terms claim.
            known.map_or_else(|| "Terms not checked".to_owned(), |m| m.tag.to_owned())
        };
        let free = id == OPENCODE_DEFAULT_MODEL || id == OPENCODE_FREE_FLASH_MODEL;
        rows.push(OpenCodePickerRow {
            id: id.to_owned(),
            name,
            tag,
            go_only: effective_go_only,
            free,
        });
    };
    // The two free models are always offered beside the paid ones.
    push(OPENCODE_DEFAULT_MODEL, false);
    push(OPENCODE_FREE_FLASH_MODEL, false);
    if console.is_empty() && go.is_empty() {
        // No fetch yet: the bundled known models stand in.
        for m in OPENCODE_MODELS {
            push(m.id, m.go_only);
        }
        push(OPENCODE_PAID_FALLBACK_MODEL, false);
        return rows;
    }
    for id in console {
        push(id, false);
    }
    // The paid fallback is always reachable beside the free rows.
    push(OPENCODE_PAID_FALLBACK_MODEL, false);
    for id in go {
        if !console.iter().any(|c| c == id) {
            push(id, true);
        }
    }
    rows
}

/// The Not available state's copy for `model` (spec §4.3): the owner-approved title
/// pattern, the plain body, and the fallback button naming the paid default. Returns
/// `(title, body, button)`.
///
/// ```
/// use delu_ai::opencode_not_available_copy;
/// let (title, body, button) = opencode_not_available_copy("Muse Ember 1.1 Free");
/// assert_eq!(title, "Muse Ember 1.1 Free doesn't work with this key");
/// assert!(body.contains("only allows its free models in its own app"));
/// assert_eq!(button, "Use DeepSeek V4.1 Flash instead");
/// ```
#[must_use]
pub fn opencode_not_available_copy(model_name: &str) -> (String, &'static str, String) {
    (
        format!("{model_name} doesn't work with this key"),
        "OpenCode only allows its free models in its own app. Pick another model, or use a Go subscription key.",
        format!(
            "Use {} instead",
            opencode_model(OPENCODE_PAID_FALLBACK_MODEL)
                .map_or(OPENCODE_PAID_FALLBACK_MODEL, |m| m.name)
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_models_carry_their_verbatim_tags() {
        let rows = opencode_picker_rows(&[], &[]);
        let ember = rows.iter().find(|r| r.id == "muse-ember-1.1-free").unwrap();
        assert_eq!(
            ember.tag,
            "Free for a limited time \u{b7} No training \u{b7} Retained 30 days \u{b7} Some regions \u{b7} Daily limit"
        );
        let flash = rows
            .iter()
            .find(|r| r.id == "deepseek-v4.1-flash-free")
            .unwrap();
        assert_eq!(
            flash.tag,
            "Free for a limited time \u{b7} Zero retention \u{b7} No training"
        );
    }

    #[test]
    fn trains_on_content_models_are_absent() {
        let rows = opencode_picker_rows(
            &["big-pickle".into(), "deepseek-v4.1-flash".into()],
            &["iceman-free".into()],
        );
        assert!(rows.iter().all(|r| r.id != "big-pickle"));
        assert!(rows.iter().all(|r| r.id != "iceman-free"));
    }

    #[test]
    fn go_only_models_cannot_be_read_picks() {
        let rows = opencode_picker_rows(&[], &["hy4-flash".into()]);
        let go = rows.iter().find(|r| r.id == "hy4-flash").unwrap();
        assert!(go.go_only);
        assert_eq!(go.tag, "Decision calls only");
        assert!(opencode_go_only("hy4-flash"));
        assert!(!opencode_go_only("deepseek-v4.1-flash"));
    }

    #[test]
    fn not_available_copy_uses_owner_words() {
        let (title, body, button) = opencode_not_available_copy("Muse Ember 1.1 Free");
        assert_eq!(title, "Muse Ember 1.1 Free doesn't work with this key");
        assert_eq!(
            body,
            "OpenCode only allows its free models in its own app. Pick another model, or use a Go subscription key."
        );
        assert_eq!(button, "Use DeepSeek V4.1 Flash instead");
    }

    #[test]
    fn unknown_models_fail_closed_with_terms_not_checked() {
        let rows = opencode_picker_rows(&["some-new-model-9".into()], &[]);
        let row = rows.iter().find(|r| r.id == "some-new-model-9").unwrap();
        assert_eq!(row.tag, "Terms not checked");
        assert!(!row.go_only && !row.free);
    }

    /// Spec §9.7 by name: the picker offers both free models with their verbatim
    /// terms, hides trains-on-content models, and tags Go-plan chat models as
    /// decision-calls-only (never a read pick).
    #[test]
    fn opencode_picker_offers_free_models_with_terms() {
        let rows = opencode_picker_rows(
            &[
                "deepseek-v4.1-flash".into(),
                "big-pickle".into(),
                "some-new-model-9".into(),
            ],
            &["hy4-flash".into()],
        );
        let ember = rows.iter().find(|r| r.id == "muse-ember-1.1-free").unwrap();
        assert_eq!(
            ember.tag,
            "Free for a limited time \u{b7} No training \u{b7} Retained 30 days \u{b7} Some regions \u{b7} Daily limit"
        );
        let flash_free = rows
            .iter()
            .find(|r| r.id == "deepseek-v4.1-flash-free")
            .unwrap();
        assert_eq!(
            flash_free.tag,
            "Free for a limited time \u{b7} Zero retention \u{b7} No training"
        );
        assert!(
            rows.iter().all(|r| r.id != "big-pickle"),
            "a trains-on-content model is absent"
        );
        let go = rows.iter().find(|r| r.id == "hy4-flash").unwrap();
        assert!(go.go_only && go.tag == "Decision calls only");
        let unknown = rows.iter().find(|r| r.id == "some-new-model-9").unwrap();
        assert_eq!(unknown.tag, "Terms not checked");
    }
}
