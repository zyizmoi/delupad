//! Simple in-memory search over titles and text.

use delu_ports::VaultPath;

use crate::index::{Index, fold_case};

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// The matching note.
    pub path: VaultPath,
    /// Its title.
    pub title: String,
    /// Higher is better.
    pub score: u32,
    /// A short excerpt around the first body match, if the body matched.
    pub snippet: Option<String>,
}

const SNIPPET_BEFORE: usize = 30;
const SNIPPET_LEN: usize = 100;
const BODY_HITS_CAP: usize = 10;

/// Case-insensitive, non-overlapping matches of `term` (folded, as chars) in `text`, counted up to
/// `cap`, and the char index of the first. Folds as it goes: no lowered copy of the note.
fn folded_matches(text: &str, term: &[char], cap: usize) -> (usize, Option<usize>) {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let (mut n, mut first) = (0, None);
    if term.is_empty() || cap == 0 {
        return (n, first);
    }
    let mut it = text.chars();
    let mut at = 0;
    loop {
        if it
            .clone()
            .map(fold)
            .take(term.len())
            .eq(term.iter().copied())
        {
            n += 1;
            first.get_or_insert(at);
            if n >= cap {
                break;
            }
            for _ in 0..term.len() {
                it.next();
            }
            at += term.len();
            continue;
        }
        if it.next().is_none() {
            break;
        }
        at += 1;
    }
    (n, first)
}

fn snippet(text: &str, at: usize) -> String {
    let s: String = text
        .chars()
        .skip(at.saturating_sub(SNIPPET_BEFORE))
        .take(SNIPPET_LEN)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    s.trim().to_owned()
}

/// Every whitespace-separated word of `query` must occur (as a substring, ignoring case) in
/// the title, file name, tags or text. Title matches rank above file name, tags and body.
pub(crate) fn search(index: &Index, query: &str, limit: usize) -> Vec<SearchHit> {
    let query = fold_case(query.trim());
    let terms: Vec<&str> = query.split_whitespace().collect();
    let term_chars: Vec<Vec<char>> = terms.iter().map(|t| t.chars().collect()).collect();
    if terms.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut hits = Vec::new();
    'notes: for entry in index.iter() {
        let meta = &entry.meta;
        let title = fold_case(&meta.title);
        let stem = fold_case(meta.path.stem());
        let mut score = if title == query { 1000 } else { 0 };
        let mut first_body = None;
        for (term, chars) in terms.iter().zip(&term_chars) {
            let mut s = 0;
            if title.starts_with(term) {
                s += 60;
            } else if title.contains(term) {
                s += 40;
            }
            if stem.contains(term) {
                s += 20;
            }
            if meta.tags.iter().any(|t| fold_case(t).contains(term)) {
                s += 15;
            }
            let (n, at) = folded_matches(&entry.text, chars, BODY_HITS_CAP);
            if let Some(at) = at {
                s += 3 * u32::try_from(n).unwrap_or(0);
                first_body.get_or_insert(at);
            }
            if s == 0 {
                continue 'notes;
            }
            score += s;
        }
        hits.push(SearchHit {
            path: meta.path.clone(),
            title: meta.title.clone(),
            score,
            snippet: first_body.map(|at| snippet(&entry.text, at)),
        });
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_matches_count_without_overlap_and_stop_at_the_cap() {
        let t: Vec<char> = "aa".chars().collect();
        assert_eq!(folded_matches("AAAAa", &t, 10), (2, Some(0)));
        assert_eq!(folded_matches("xAaxaa", &t, 1), (1, Some(1)));
        let e: Vec<char> = "école".chars().collect();
        assert_eq!(folded_matches("the ÉCOLE text", &e, 10), (1, Some(4)));
        assert_eq!(folded_matches("nothing", &e, 10), (0, None));
    }

    fn index(files: &[(&str, &str)]) -> Index {
        let mut ix = Index::default();
        for (p, t) in files {
            ix.insert(&VaultPath::new(*p).unwrap(), (*t).to_owned());
        }
        ix
    }

    #[test]
    fn title_beats_body_and_all_terms_required() {
        let ix = index(&[
            ("a.md", "# Parking rules\n\nnothing"),
            ("b.md", "# Other\n\nparking parking parking rules"),
            ("c.md", "# Else\n\nparking only"),
        ]);
        let hits = search(&ix, "parking RULES", 10);
        let names: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
        assert_eq!(names, ["a.md", "b.md"]);
        assert!(
            hits[1]
                .snippet
                .as_deref()
                .is_some_and(|s| s.contains("parking"))
        );
    }

    #[test]
    fn empty_query_limit_and_snippet() {
        let ix = index(&[
            ("a.md", "# A\n\nline one\nthe ÉCOLE text"),
            ("b.md", "école"),
        ]);
        assert_eq!(search(&ix, "   ", 5).len(), 0);
        assert_eq!(search(&ix, "x", 0).len(), 0);
        assert_eq!(search(&ix, "école", 1).len(), 1);
        let h = &search(&ix, "école", 10)[0];
        assert!(h.snippet.as_deref().unwrap_or("").contains("ÉCOLE"));
    }

    #[test]
    fn tags_and_file_names_match() {
        let ix = index(&[("Zoning.md", "plain"), ("n.md", "hello #housing")]);
        assert_eq!(search(&ix, "zon", 5)[0].path.as_str(), "Zoning.md");
        assert_eq!(search(&ix, "housing", 5)[0].path.as_str(), "n.md");
    }
}
