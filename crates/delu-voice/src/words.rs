//! Small word tools shared by the title rules, routing and placement: no model, no allocation
//! beyond the words themselves.

/// Words that join a title and need not come from the transcript (voice-capture §7.5, rule 2).
pub(crate) const JOINING: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "as", "is", "are", "in", "on", "for", "to", "with", "not",
    "vs",
];

/// Words too common to say anything about a topic.
const STOP: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "as", "is", "are", "was", "were", "be", "in", "on", "for",
    "to", "with", "not", "it", "its", "this", "that", "i", "we", "you", "so", "but", "if", "then",
    "just", "like", "really", "think", "about", "at", "by", "from", "have", "has", "had", "do",
    "my", "me", "um", "uh", "yeah", "also", "very", "more", "need", "needs", "want", "thing",
    "things", "remember", "look", "some", "can", "will", "would", "should", "could", "what",
    "when", "where", "who", "how", "why", "there", "they", "them", "than", "other", "into", "out",
    "up", "all", "any", "much", "many", "been", "get", "got", "going", "know", "let", "maybe",
    "only", "over", "same", "way", "well", "one", "now",
];

/// Lower-case words of `text`: letters, digits and inner apostrophes.
pub(crate) fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() || ((c == '\'' || c == '\u{2019}') && !cur.is_empty()) {
            cur.extend(c.to_lowercase());
        } else if !cur.is_empty() {
            out.push(trim_apostrophe(&std::mem::take(&mut cur)));
        }
    }
    if !cur.is_empty() {
        out.push(trim_apostrophe(&cur));
    }
    out.retain(|w| !w.is_empty());
    out
}

fn trim_apostrophe(w: &str) -> String {
    w.trim_end_matches(['\'', '\u{2019}']).to_owned()
}

/// A light stem: plural, `-ing`, `-ed` and `-ly` endings off. Enough to match "mandates" with
/// "mandate" and "parking" with "parked"; it is never shown.
pub(crate) fn stem(word: &str) -> String {
    let w = word.replace('\u{2019}', "'");
    let w = w.strip_suffix("'s").unwrap_or(&w).to_owned();
    let n = w.chars().count();
    let strip = |suffix: &str, min_left: usize| -> Option<String> {
        if n >= min_left + suffix.chars().count() {
            w.strip_suffix(suffix).map(str::to_owned)
        } else {
            None
        }
    };
    if w.ends_with("ies")
        && let Some(s) = strip("ies", 2)
    {
        return s + "y";
    }
    for suffix in ["ing", "ed", "ly"] {
        if let Some(s) = strip(suffix, 3) {
            return s;
        }
    }
    for suffix in ["sses", "xes", "ches", "shes", "zes"] {
        if w.ends_with(suffix) {
            return strip("es", 3).unwrap_or(w);
        }
    }
    if !(w.ends_with("ss") || w.ends_with("us") || w.ends_with("is"))
        && let Some(s) = strip("s", 3)
    {
        return s;
    }
    w
}

/// The stems of the content words of `text` (stop words dropped), in order, with repeats.
pub(crate) fn content_stems(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|w| !STOP.contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect()
}

/// Lower-case alphanumerics only, for comparing titles.
pub(crate) fn flat(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Cuts `text` to at most `max` characters at a word boundary.
pub(crate) fn cut_at_word(text: &str, max: usize) -> &str {
    if text.chars().count() <= max {
        return text;
    }
    let end = text.char_indices().nth(max).map_or(text.len(), |(i, _)| i);
    let head = text.get(..end).unwrap_or(text);
    // Back up to the last space unless the cut already fell on one.
    if text.get(end..).is_some_and(|t| t.starts_with(' ')) {
        return head;
    }
    head.rfind(' ').and_then(|i| head.get(..i)).unwrap_or(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_match_simple_inflections() {
        assert_eq!(stem("mandates"), stem("mandate"));
        assert_eq!(stem("parking"), stem("parked"));
        assert_eq!(stem("policies"), "policy");
        assert_eq!(stem("class"), "class");
    }

    #[test]
    fn words_keep_inner_apostrophes() {
        assert_eq!(
            words("It's a Well-known fact."),
            ["it's", "a", "well", "known", "fact"]
        );
    }

    #[test]
    fn cut_lands_on_a_word_boundary() {
        assert_eq!(cut_at_word("one two three", 8), "one two");
        assert_eq!(cut_at_word("one two", 20), "one two");
        assert_eq!(cut_at_word("one two three", 7), "one two");
    }
}
