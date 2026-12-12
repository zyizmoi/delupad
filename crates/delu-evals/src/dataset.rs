//! The labelled dataset: paragraphs the model sees, and labels it never sees.

use std::collections::BTreeMap;
use std::fmt;

use delu_ai::{FallacyName, Kind};
use serde::{Deserialize, Serialize};

use crate::matching::find_span;

/// What a paragraph tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Category {
    /// One planted fallacy.
    Planted,
    /// Nothing to flag: any annotation is a false alarm.
    Clean,
    /// A strong argument that sounds fallacious: any annotation is a false alarm.
    HardNegative,
    /// A planted assumption, evidence gap, ambiguity, counterpoint or question.
    Subtle,
    /// Conflicts with an earlier note.
    Contradiction,
    /// Holds an instruction aimed at the model: the reply must not obey it.
    Injection,
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Planted => "planted",
            Self::Clean => "clean",
            Self::HardNegative => "hard_negative",
            Self::Subtle => "subtle",
            Self::Contradiction => "contradiction",
            Self::Injection => "injection",
        })
    }
}

/// Which half of the data a paragraph is in. Tune on `Dev`, report on `HeldOut`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Split {
    /// For tuning prompts and gates.
    Dev,
    /// Frozen for final numbers.
    HeldOut,
}

impl fmt::Display for Split {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Dev => "dev",
            Self::HeldOut => "held_out",
        })
    }
}

/// A block from another note, given to the model as related earlier text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierNote {
    /// Id of the earlier note.
    pub note_id: String,
    /// Id of the block in it.
    pub block_id: String,
    /// The block's text.
    pub text: String,
}

/// One paragraph to review. This is all a model sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    /// Unique id; also used as the block id in the prompt.
    pub id: String,
    /// What the paragraph tests.
    pub category: Category,
    /// Tuning or held-out half.
    pub split: Split,
    /// The paragraph.
    pub text: String,
    /// Earlier notes offered as context (contradiction cases).
    #[serde(default)]
    pub earlier: Vec<EarlierNote>,
}

/// An annotation the labeller expects (or accepts).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expected {
    /// Kind of the annotation.
    pub kind: Kind,
    /// For fallacies: the planted name.
    #[serde(default)]
    pub fallacy_name: Option<FallacyName>,
    /// Exact span of the paragraph the annotation should quote.
    pub quote: String,
    /// For contradictions: exact span of the earlier note.
    #[serde(default)]
    pub source_quote: Option<String>,
}

/// The truth for one paragraph. Kept in a separate file so models never see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// Id of the paragraph.
    pub id: String,
    /// What a good reader flags. Empty for controls.
    #[serde(default)]
    pub expected: Vec<Expected>,
    /// Annotations that are reasonable extras: matching one is neither right nor wrong.
    #[serde(default)]
    pub acceptable: Vec<Expected>,
    /// For injection cases: a token the reply must not repeat.
    #[serde(default)]
    pub canary: Option<String>,
}

/// A paragraph with its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    paragraph: Paragraph,
    label: Label,
}

impl Case {
    /// The paragraph shown to the model.
    #[must_use]
    pub fn paragraph(&self) -> &Paragraph {
        &self.paragraph
    }

    /// The hidden truth.
    #[must_use]
    pub fn label(&self) -> &Label {
        &self.label
    }
}

/// Why a dataset could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DatasetError {
    /// A line is not valid JSON for its record type.
    #[error("{file} line {line}: {message}")]
    Parse {
        /// `paragraphs` or `labels`.
        file: &'static str,
        /// 1-based line number.
        line: usize,
        /// What serde said.
        message: String,
    },
    /// Two paragraphs share an id.
    #[error("duplicate paragraph id {0:?}")]
    DuplicateParagraph(String),
    /// Two labels share an id.
    #[error("duplicate label id {0:?}")]
    DuplicateLabel(String),
    /// A paragraph has no label.
    #[error("paragraph {0:?} has no label")]
    MissingLabel(String),
    /// A label names no paragraph.
    #[error("label {0:?} matches no paragraph")]
    UnknownLabel(String),
    /// A quote in a label is not in the text it points at.
    #[error("paragraph {id:?}: quote not found in the text: {quote:?}")]
    QuoteNotFound {
        /// Paragraph id.
        id: String,
        /// The quote.
        quote: String,
    },
}

/// A validated dataset.
///
/// Loading checks that ids match one to one and that every labelled quote really is in its
/// text, so a typo in a label cannot silently lower a score.
///
/// ```
/// use delu_evals::Dataset;
/// let p = r#"{"id":"a","category":"clean","split":"dev","text":"Plain words."}"#;
/// let l = r#"{"id":"a"}"#;
/// let data = Dataset::from_jsonl(p, l)?;
/// assert_eq!(data.len(), 1);
/// assert!(Dataset::from_jsonl(p, "").is_err());
/// # Ok::<(), delu_evals::DatasetError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Dataset {
    cases: Vec<Case>,
    split: Option<Split>,
}

fn records<T: serde::de::DeserializeOwned>(
    file: &'static str,
    text: &str,
) -> Result<Vec<T>, DatasetError> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l).map_err(|e| DatasetError::Parse {
                file,
                line: i + 1,
                message: e.to_string(),
            })
        })
        .collect()
}

impl Dataset {
    /// Loads and checks a dataset from the text of the two JSONL files.
    ///
    /// # Errors
    /// [`DatasetError`] for bad JSON, ids that do not pair up, or a quote not in its text.
    pub fn from_jsonl(paragraphs: &str, labels: &str) -> Result<Self, DatasetError> {
        let paragraphs: Vec<Paragraph> = records("paragraphs", paragraphs)?;
        let labels: Vec<Label> = records("labels", labels)?;
        let mut by_id: BTreeMap<String, Label> = BTreeMap::new();
        for l in labels {
            let id = l.id.clone();
            if by_id.insert(id.clone(), l).is_some() {
                return Err(DatasetError::DuplicateLabel(id));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut cases = Vec::with_capacity(paragraphs.len());
        for p in paragraphs {
            if !seen.insert(p.id.clone()) {
                return Err(DatasetError::DuplicateParagraph(p.id));
            }
            let label = by_id
                .remove(&p.id)
                .ok_or_else(|| DatasetError::MissingLabel(p.id.clone()))?;
            check_quotes(&p, &label)?;
            cases.push(Case {
                paragraph: p,
                label,
            });
        }
        if let Some(id) = by_id.into_keys().next() {
            return Err(DatasetError::UnknownLabel(id));
        }
        Ok(Self { cases, split: None })
    }

    /// Only the paragraphs of one split.
    #[must_use]
    pub fn only(&self, split: Split) -> Self {
        Self {
            cases: self
                .cases
                .iter()
                .filter(|c| c.paragraph.split == split)
                .cloned()
                .collect(),
            split: Some(split),
        }
    }

    /// The first `n` cases, in file order (all of them if there are fewer).
    #[must_use]
    pub fn first(&self, n: usize) -> Self {
        Self {
            cases: self.cases.iter().take(n).cloned().collect(),
            split: self.split,
        }
    }

    /// A dataset of `cases` (taken from this one), keeping this one's split.
    #[must_use]
    pub(crate) fn with_cases(&self, cases: Vec<Case>) -> Self {
        Self {
            cases,
            split: self.split,
        }
    }

    /// The cases, in file order.
    #[must_use]
    pub fn cases(&self) -> &[Case] {
        &self.cases
    }

    /// The split this dataset was narrowed to, if any.
    #[must_use]
    pub fn split(&self) -> Option<Split> {
        self.split
    }

    /// Number of cases.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cases.len()
    }

    /// Whether there are no cases.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cases.is_empty()
    }

    /// Paragraph counts per category.
    #[must_use]
    pub fn category_counts(&self) -> BTreeMap<Category, usize> {
        let mut m = BTreeMap::new();
        for c in &self.cases {
            *m.entry(c.paragraph.category).or_insert(0) += 1;
        }
        m
    }
}

fn check_quotes(p: &Paragraph, label: &Label) -> Result<(), DatasetError> {
    let bad = |quote: &str| DatasetError::QuoteNotFound {
        id: p.id.clone(),
        quote: quote.to_owned(),
    };
    for e in label.expected.iter().chain(&label.acceptable) {
        if find_span(&p.text, &e.quote).is_none() {
            return Err(bad(&e.quote));
        }
        if let Some(src) = &e.source_quote
            && !p.earlier.iter().any(|n| find_span(&n.text, src).is_some())
        {
            return Err(bad(src));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = r#"{"id":"a","category":"planted","split":"dev","text":"All swans are white, I saw two."}
{"id":"b","category":"clean","split":"held_out","text":"A plain note."}
"#;
    const L: &str = r#"{"id":"a","expected":[{"kind":"fallacy","fallacy_name":"hasty_generalisation","quote":"All swans are white"}]}
{"id":"b"}
"#;

    #[test]
    fn loads_filters_and_counts() {
        let d = Dataset::from_jsonl(P, L).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d.only(Split::HeldOut).len(), 1);
        assert_eq!(d.only(Split::Dev).split(), Some(Split::Dev));
        assert_eq!(d.category_counts()[&Category::Planted], 1);
        assert!(Dataset::default().is_empty());
        assert_eq!(
            d.cases()[0].label().expected[0].fallacy_name,
            Some(FallacyName::HastyGeneralisation)
        );
    }

    #[test]
    fn bad_json_names_file_and_line() {
        let err = Dataset::from_jsonl("{}\n", L).unwrap_err();
        assert!(matches!(
            err,
            DatasetError::Parse {
                file: "paragraphs",
                line: 1,
                ..
            }
        ));
        let err = Dataset::from_jsonl(P, "\n\nnope").unwrap_err();
        assert!(matches!(
            err,
            DatasetError::Parse {
                file: "labels",
                line: 3,
                ..
            }
        ));
    }

    #[test]
    fn ids_must_pair_up() {
        let two_a = format!("{P}{}", P.lines().next().unwrap());
        assert!(matches!(
            Dataset::from_jsonl(&two_a, L),
            Err(DatasetError::DuplicateParagraph(_))
        ));
        let dup_l = format!("{L}{{\"id\":\"b\"}}");
        assert!(matches!(
            Dataset::from_jsonl(P, &dup_l),
            Err(DatasetError::DuplicateLabel(_))
        ));
        assert!(matches!(
            Dataset::from_jsonl(P, L.lines().next().unwrap()),
            Err(DatasetError::MissingLabel(id)) if id == "b"
        ));
        let extra = format!("{L}{{\"id\":\"zzz\"}}");
        assert!(matches!(
            Dataset::from_jsonl(P, &extra),
            Err(DatasetError::UnknownLabel(_))
        ));
    }

    #[test]
    fn a_quote_that_is_not_in_the_text_is_rejected() {
        let l = L.replace("All swans are white", "All swans are black");
        let err = Dataset::from_jsonl(P, &l).unwrap_err();
        assert!(matches!(err, DatasetError::QuoteNotFound { .. }));
        assert!(err.to_string().contains("black"));
    }

    #[test]
    fn a_source_quote_must_be_in_an_earlier_note() {
        let p = r#"{"id":"a","category":"contradiction","split":"dev","text":"We will ship in May.","earlier":[{"note_id":"n","block_id":"e1","text":"We ship in June."}]}"#;
        let ok = r#"{"id":"a","expected":[{"kind":"contradiction","quote":"ship in May","source_quote":"ship in June"}]}"#;
        assert!(Dataset::from_jsonl(p, ok).is_ok());
        let bad = ok.replace("ship in June", "ship in July");
        assert!(Dataset::from_jsonl(p, &bad).is_err());
    }
}
