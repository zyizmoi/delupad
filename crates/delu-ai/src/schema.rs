//! The critique response schema: flat and provider-safe. There is deliberately
//! no field that could carry replacement wording.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ids::{BlockId, NoteId};

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident => $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name { $($(#[$vm])* #[serde(rename = $s)] $var),+ }
        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result { f.write_str(self.as_str()) }
        }
        impl $name {
            /// Every value, in schema order.
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            /// The wire name.
            pub fn as_str(self) -> &'static str { match self { $($name::$var => $s),+ } }
            /// Parses a wire name; `None` if unknown.
            pub fn parse(s: &str) -> Option<$name> {
        // Forgiving in form: case, surrounding space and space/hyphen
        // separators all read as the wire spelling ("evidence gap",
        // "Assumption", "EVIDENCE-GAP").
        let n: String = s
            .trim()
            .chars()
            .map(|c| if c == ' ' || c == '-' { '_' } else { c })
            .collect::<String>()
            .to_lowercase();
        match n.as_str() { $($s => Some($name::$var),)+ _ => None }
    }
        }
    };
}

str_enum! {
    /// What an annotation is.
    Kind {
        /// A solid opposing point.
        Counterpoint => "counterpoint",
        /// The strongest opposing view, not a verdict.
        Steelman => "steelman",
        /// A named logical fallacy.
        Fallacy => "fallacy",
        /// An unstated assumption.
        Assumption => "assumption",
        /// Conflict with an earlier note.
        Contradiction => "contradiction",
        /// A probing question.
        Question => "question",
        /// A claim missing evidence.
        EvidenceGap => "evidence_gap",
        /// Wording open to two readings.
        Ambiguity => "ambiguity",
    }
}

str_enum! {
    /// The fixed list of fallacy names.
    FallacyName {
        /// Attacking the person.
        AdHominem => "ad_hominem",
        /// Misrepresenting a view to defeat it.
        StrawMan => "straw_man",
        /// Only two options offered.
        FalseDilemma => "false_dilemma",
        /// Unsupported chain of consequences.
        SlipperySlope => "slippery_slope",
        /// Conclusion from too few cases.
        HastyGeneralisation => "hasty_generalisation",
        /// Conclusion assumed in a premise.
        CircularReasoning => "circular_reasoning",
        /// Truth by authority alone.
        AppealToAuthority => "appeal_to_authority",
        /// Truth by popularity.
        AppealToPopularity => "appeal_to_popularity",
        /// Natural means good.
        AppealToNature => "appeal_to_nature",
        /// After, therefore because.
        PostHoc => "post_hoc",
        /// A word shifts meaning.
        Equivocation => "equivocation",
        /// Selecting favourable evidence.
        CherryPicking => "cherry_picking",
        /// Demanding disproof instead of proving.
        BurdenOfProofShift => "burden_of_proof_shift",
        /// Retreating from a bold claim to a safe one.
        MotteAndBailey => "motte_and_bailey",
        /// Parts and wholes confused.
        CompositionDivision => "composition_division",
        /// Redefining to exclude counterexamples.
        NoTrueScotsman => "no_true_scotsman",
    }
}

str_enum! {
    /// How much it matters.
    Severity {
        /// Small.
        Minor => "minor",
        /// Medium.
        Moderate => "moderate",
        /// Large.
        Major => "major",
    }
}

str_enum! {
    /// How sure the model is.
    Confidence {
        /// Speculative.
        Low => "low",
        /// Reasonable.
        Medium => "medium",
        /// Would bet on it.
        High => "high",
    }
}

/// A quoted span from another (earlier) note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// Note holding the quote.
    pub note_id: NoteId,
    /// Block holding the quote.
    pub block_id: BlockId,
    /// Verbatim text from that block.
    pub quote: String,
}

/// One annotation as the model returns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAnnotation {
    /// One of the `<review>` block ids.
    pub block_id: BlockId,
    /// Verbatim span from the block, at most 200 characters.
    pub quote: String,
    /// Annotation kind.
    pub kind: Kind,
    /// Fallacy name; empty string on the wire unless `kind` is `fallacy`.
    #[serde(default, with = "fallacy_name_wire")]
    pub fallacy_name: Option<FallacyName>,
    /// Importance.
    pub severity: Severity,
    /// Model confidence.
    pub confidence: Confidence,
    /// At most 8 words.
    pub title: String,
    /// At most 60 words; never proposes wording.
    pub body: String,
    /// Optional probing question, empty if none.
    #[serde(default)]
    pub question_for_author: String,
    /// Earlier-note quotes; required for contradictions.
    #[serde(default)]
    pub sources: Vec<Source>,
}

/// The full model reply.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CritiqueResponse {
    /// Annotations, possibly empty.
    #[serde(default)]
    pub annotations: Vec<AiAnnotation>,
    /// True when nothing deserves the author's attention.
    #[serde(default)]
    pub nothing_to_flag: bool,
}

// Reason: serde's `with` contract fixes these signatures (`&Option<T>`, by-ref Copy).
#[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
mod fallacy_name_wire {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::FallacyName;

    pub fn serialize<S: Serializer>(v: &Option<FallacyName>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(v.map_or("", FallacyName::as_str))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<FallacyName>, D::Error> {
        let s = String::deserialize(d)?;
        if s.is_empty() {
            return Ok(None);
        }
        FallacyName::parse(&s)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown fallacy name {s:?}")))
    }
}

/// JSON schema of [`CritiqueResponse`]. Flat: all fields required, no
/// `oneOf`/`anyOf`, no recursion, no length keywords (lengths are checked
/// client side). Unchanged for cloud requests.
pub fn critique_json_schema() -> Value {
    critique_json_schema_for(Kind::ALL, false)
}

/// The critique schema over one kind list, optionally bounded. The list is
/// the same one the prompt names and the check enforces, so the three
/// cannot drift: a local model is offered only the kinds it may show, and
/// the bounds (`maxItems`, `maxLength`) keep a local reply inside its
/// output budget where the server honours them (Ollama does).
pub fn critique_json_schema_for(kinds: &[Kind], bounded: bool) -> Value {
    let mut schema = critique_json_schema_bare(kinds);
    if bounded {
        if let Some(annotations) = schema.pointer_mut("/properties/annotations") {
            annotations["maxItems"] = json!(6);
        }
        let fields: [(&str, u64); 4] = [
            ("quote", 200),
            ("title", 80),
            ("body", 600),
            ("question_for_author", 300),
        ];
        for (name, max) in fields {
            if let Some(field) =
                schema.pointer_mut(&format!("/properties/annotations/items/properties/{name}"))
            {
                field["maxLength"] = json!(max);
            }
        }
    }
    schema
}

fn critique_json_schema_bare(kinds: &[Kind]) -> Value {
    let strs = |xs: &[&str]| xs.iter().map(|s| json!(s)).collect::<Vec<_>>();
    let mut fallacies = vec![json!("")];
    fallacies.extend(FallacyName::ALL.iter().map(|n| json!(n.as_str())));
    let names = |xs: Vec<&str>| strs(&xs);
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["annotations", "nothing_to_flag"],
        "properties": {
            "annotations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["block_id", "quote", "kind", "fallacy_name", "severity",
                        "confidence", "title", "body", "question_for_author", "sources"],
                    "properties": {
                        "block_id": {"type": "string"},
                        "quote": {"type": "string"},
                        "kind": {"type": "string",
                            "enum": names(kinds.iter().map(|k| k.as_str()).collect())},
                        "fallacy_name": {"type": "string", "enum": fallacies},
                        "severity": {"type": "string",
                            "enum": names(Severity::ALL.iter().map(|k| k.as_str()).collect())},
                        "confidence": {"type": "string",
                            "enum": names(Confidence::ALL.iter().map(|k| k.as_str()).collect())},
                        "title": {"type": "string"},
                        "body": {"type": "string"},
                        "question_for_author": {"type": "string"},
                        "sources": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "additionalProperties": false,
                                "required": ["note_id", "block_id", "quote"],
                                "properties": {
                                    "note_id": {"type": "string"},
                                    "block_id": {"type": "string"},
                                    "quote": {"type": "string"}
                                }
                            }
                        }
                    }
                }
            },
            "nothing_to_flag": {"type": "boolean"}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(v: &Value, f: &mut impl FnMut(&str)) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    f(k);
                    walk(x, f);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, f)),
            _ => {}
        }
    }

    #[test]
    fn cloud_schema_is_unchanged_and_local_is_bounded() {
        assert_eq!(
            critique_json_schema(),
            critique_json_schema_for(Kind::ALL, false)
        );
        let local = critique_json_schema_for(&crate::LOCAL_TIER_KINDS, true);
        assert_eq!(
            local.pointer("/properties/annotations/maxItems"),
            Some(&json!(6))
        );
        for (field, max) in [
            ("quote", 200),
            ("title", 80),
            ("body", 600),
            ("question_for_author", 300),
        ] {
            assert_eq!(
                local.pointer(&format!(
                    "/properties/annotations/items/properties/{field}/maxLength"
                )),
                Some(&json!(max)),
                "{field}"
            );
        }
        assert_eq!(
            local.pointer("/properties/annotations/items/properties/kind/enum"),
            Some(&json!(
                crate::LOCAL_TIER_KINDS
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
            )),
        );
    }

    #[test]
    fn schema_is_flat_and_provider_safe() {
        let mut keys = Vec::new();
        walk(&critique_json_schema(), &mut |k| keys.push(k.to_string()));
        for banned in [
            "oneOf",
            "anyOf",
            "allOf",
            "$ref",
            "minLength",
            "maxLength",
            "minimum",
            "maximum",
        ] {
            assert!(!keys.iter().any(|k| k == banned), "{banned}");
        }
    }

    #[test]
    fn schema_lists_sixteen_fallacies_and_eight_kinds() {
        let s = critique_json_schema();
        let items = &s["properties"]["annotations"]["items"]["properties"];
        assert_eq!(
            items["kind"]["enum"],
            json!([
                "counterpoint",
                "steelman",
                "fallacy",
                "assumption",
                "contradiction",
                "question",
                "evidence_gap",
                "ambiguity",
            ])
        );
        // "" is "not a fallacy".
        assert_eq!(
            items["fallacy_name"]["enum"],
            json!([
                "",
                "ad_hominem",
                "straw_man",
                "false_dilemma",
                "slippery_slope",
                "hasty_generalisation",
                "circular_reasoning",
                "appeal_to_authority",
                "appeal_to_popularity",
                "appeal_to_nature",
                "post_hoc",
                "equivocation",
                "cherry_picking",
                "burden_of_proof_shift",
                "motte_and_bailey",
                "composition_division",
                "no_true_scotsman",
            ])
        );
    }

    #[test]
    fn schema_required_matches_struct_fields() {
        let a = AiAnnotation {
            block_id: "b".into(),
            quote: "q".into(),
            kind: Kind::Question,
            fallacy_name: None,
            severity: Severity::Minor,
            confidence: Confidence::Low,
            title: "t".into(),
            body: "b".into(),
            question_for_author: String::new(),
            sources: vec![],
        };
        let v = serde_json::to_value(&a).unwrap();
        let s = critique_json_schema();
        let req = s["properties"]["annotations"]["items"]["required"]
            .as_array()
            .unwrap();
        for r in req {
            assert!(v.get(r.as_str().unwrap()).is_some(), "{r}");
        }
        assert_eq!(req.len(), v.as_object().unwrap().len());
        assert_eq!(v["fallacy_name"], "");
    }

    #[test]
    fn round_trip_and_unknown_fallacy_rejected() {
        let r: CritiqueResponse = serde_json::from_value(json!({
            "annotations": [{"block_id":"b","quote":"q","kind":"fallacy","fallacy_name":"post_hoc",
              "severity":"major","confidence":"high","title":"t","body":"b","extra":1}],
            "nothing_to_flag": false
        }))
        .unwrap();
        assert_eq!(r.annotations[0].fallacy_name, Some(FallacyName::PostHoc));
        let bad = serde_json::from_value::<CritiqueResponse>(json!({
            "annotations": [{"block_id":"b","quote":"q","kind":"fallacy","fallacy_name":"vibes",
              "severity":"major","confidence":"high","title":"t","body":"b"}]
        }));
        assert!(bad.is_err());
    }

    #[test]
    fn enum_parse_round_trips() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.as_str()), Some(*k));
        }
        assert!(Confidence::Low < Confidence::High);
        assert!(Severity::Minor < Severity::Major);
    }
}
