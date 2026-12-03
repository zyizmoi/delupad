//! Key-wise three-way merge of YAML frontmatter.

use delu_md::frontmatter_get_list;
use std::fmt::Write as _;

/// A frontmatter block: the whole text from the opening to the closing fence (no line break
/// after it) and the text between the fences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fm<'a> {
    pub head: &'a str,
    pub raw: &'a str,
}

/// A property whose two sides changed differently; ours was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyConflict {
    pub key: String,
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

/// A top-level key with its value and continuation lines.
#[derive(Debug, Clone, Copy)]
struct Entry<'a> {
    key: &'a str,
    text: &'a str,
}

fn entries(raw: &str) -> Vec<Entry<'_>> {
    let mut out: Vec<Entry<'_>> = Vec::new();
    let mut start = 0;
    let mut key = "";
    let mut pos = 0;
    for line in raw.split_inclusive('\n') {
        let first = line.chars().next();
        let is_key =
            first.is_some_and(|c| !c.is_whitespace() && c != '-' && c != '#') && line.contains(':');
        if is_key {
            if pos > start {
                out.push(Entry {
                    key,
                    text: raw.get(start..pos).unwrap_or_default(),
                });
            }
            start = pos;
            key = line.split(':').next().unwrap_or_default().trim();
        }
        pos += line.len();
    }
    if pos > start {
        out.push(Entry {
            key,
            text: raw.get(start..pos).unwrap_or_default(),
        });
    }
    out
}

fn find<'a>(es: &[Entry<'a>], key: &str) -> Option<&'a str> {
    es.iter().find(|e| e.key == key).map(|e| e.text)
}

fn list_of(entry: &str) -> Option<Vec<String>> {
    let (key, rest) = entry.split_once(':')?;
    let value = rest.lines().next().unwrap_or_default().trim();
    // A plain scalar is not a list, even though the list reader would wrap it in one.
    if !(value.is_empty() || value.starts_with(['[', '#'])) {
        return None;
    }
    let key = key.trim();
    frontmatter_get_list(&format!("---\n{}---\n", entry.replace("\r\n", "\n")), key)
}

fn quote(item: &str) -> String {
    let plain = !item.is_empty()
        && item.trim() == item
        && !item.contains(|c: char| ":,#[]{}\"'&*!|>%@`\\".contains(c) || c.is_control())
        && !item.starts_with('-');
    if plain {
        item.to_string()
    } else {
        let escaped = item.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    }
}

/// Merges two list-valued entries as sets: adds from both sides, removals from either.
fn merge_list(
    key: &str,
    base: Option<&str>,
    ours: &str,
    theirs: &str,
    eol: &str,
) -> Option<String> {
    let base_items = match base {
        Some(b) => list_of(b)?,
        None => Vec::new(),
    };
    let (o, t) = (list_of(ours)?, list_of(theirs)?);
    let mut merged: Vec<&String> = o
        .iter()
        .filter(|i| !base_items.contains(i) || t.contains(i))
        .collect();
    merged.extend(
        t.iter()
            .filter(|i| !o.contains(i) && !base_items.contains(i)),
    );
    let inline = ours
        .split_once(':')
        .is_some_and(|(_, v)| v.trim_start().starts_with('['));
    let mut out = String::new();
    if merged.is_empty() || inline {
        let items: Vec<String> = merged.iter().map(|i| quote(i)).collect();
        let _ = write!(out, "{key}: [{}]{eol}", items.join(", "));
    } else {
        let indent: String = ours
            .lines()
            .find(|l| l.trim_start().starts_with("- "))
            .map_or_else(
                || "  ".to_string(),
                |l| l.chars().take_while(|c| c.is_whitespace()).collect(),
            );
        let _ = write!(out, "{key}:{eol}");
        for i in merged {
            let _ = write!(out, "{indent}- {}{eol}", quote(i));
        }
    }
    Some(out)
}

fn with_eol(text: &str, eol: &str) -> String {
    if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}{eol}")
    }
}

fn head_of(f: Option<Fm<'_>>) -> Option<&str> {
    f.map(|f| f.head)
}

fn raw_of(f: Option<Fm<'_>>) -> Vec<Entry<'_>> {
    entries(f.map_or("", |f| f.raw))
}

/// Merges frontmatter key by key. Returns the merged block (`None` for no frontmatter) and the
/// properties that could not be merged.
pub(crate) fn merge(
    base: Option<Fm<'_>>,
    ours: Option<Fm<'_>>,
    theirs: Option<Fm<'_>>,
    eol: &str,
) -> (Option<String>, Vec<KeyConflict>) {
    let heads = head_of;
    let keep = |f: Option<Fm<'_>>| (heads(f).map(str::to_string), Vec::new());
    if heads(ours) == heads(theirs) || heads(theirs) == heads(base) {
        return keep(ours);
    }
    if heads(ours) == heads(base) {
        return keep(theirs);
    }
    let raw = raw_of;
    let (be, oe, te) = (raw(base), raw(ours), raw(theirs));
    let mut keys: Vec<&str> = oe.iter().map(|e| e.key).collect();
    for e in &te {
        if !keys.contains(&e.key) {
            keys.push(e.key);
        }
    }
    let (mut body, mut conflicts) = (String::new(), Vec::new());
    for key in keys {
        let (b, o, t) = (find(&be, key), find(&oe, key), find(&te, key));
        let chosen = if o == t || t == b {
            o
        } else if o == b {
            t
        } else {
            match (o, t) {
                (Some(o), Some(t)) => {
                    if let Some(m) = merge_list(key, b, o, t, eol) {
                        body.push_str(&m);
                    } else {
                        conflicts.push(KeyConflict {
                            key: key.to_string(),
                            base: b.unwrap_or_default().trim_end().to_string(),
                            ours: o.trim_end().to_string(),
                            theirs: t.trim_end().to_string(),
                        });
                        body.push_str(&with_eol(o, eol));
                    }
                    continue;
                }
                // One side deleted the key, the other changed it: keep the change.
                (o, t) => o.or(t),
            }
        };
        if let Some(text) = chosen {
            body.push_str(&with_eol(text, eol));
        }
    }
    (Some(format!("---{eol}{body}---")), conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fm(head: &str) -> Fm<'_> {
        let raw = head
            .strip_prefix("---\n")
            .and_then(|r| r.strip_suffix("---"))
            .unwrap_or_default();
        Fm { head, raw }
    }

    fn run(base: &str, ours: &str, theirs: &str) -> (String, usize) {
        let (head, conflicts) = merge(Some(fm(base)), Some(fm(ours)), Some(fm(theirs)), "\n");
        (head.unwrap_or_default(), conflicts.len())
    }

    #[test]
    fn splits_entries() {
        let es = entries("# c\ntitle: x\ntags:\n  - a\n  - b\nn: 1\n");
        let keys: Vec<_> = es.iter().map(|e| e.key).collect();
        assert_eq!(keys, ["", "title", "tags", "n"]);
        assert_eq!(es[2].text, "tags:\n  - a\n  - b\n");
    }

    #[test]
    fn different_keys_merge() {
        let (h, c) = run(
            "---\ntitle: A\nn: 1\n---",
            "---\ntitle: B\nn: 1\n---",
            "---\ntitle: A\nn: 2\n---",
        );
        assert_eq!((h.as_str(), c), ("---\ntitle: B\nn: 2\n---", 0));
    }

    #[test]
    fn block_tags_union() {
        let (h, c) = run(
            "---\ntags:\n  - a\n---",
            "---\ntags:\n  - a\n  - b\n---",
            "---\ntags:\n  - a\n  - c\n---",
        );
        assert_eq!((h.as_str(), c), ("---\ntags:\n  - a\n  - b\n  - c\n---", 0));
    }

    #[test]
    fn inline_tags_union_and_removal() {
        let (h, _) = run(
            "---\ntags: [a, b]\n---",
            "---\ntags: [a]\n---",
            "---\ntags: [a, b, c]\n---",
        );
        assert_eq!(h, "---\ntags: [a, c]\n---");
    }

    #[test]
    fn same_scalar_changed_differently_keeps_ours() {
        let (h, c) = run("---\nt: A\n---", "---\nt: B\n---", "---\nt: C\n---");
        assert_eq!((h.as_str(), c), ("---\nt: B\n---", 1));
    }

    #[test]
    fn delete_versus_change_keeps_change() {
        let (h, c) = run(
            "---\nt: A\nu: 1\n---",
            "---\nu: 1\n---",
            "---\nt: C\nu: 1\n---",
        );
        assert_eq!((h.as_str(), c), ("---\nu: 1\nt: C\n---", 0));
    }

    #[test]
    fn added_on_one_side() {
        let (h, _) = run("---\na: 1\n---", "---\na: 1\nb: 2\n---", "---\na: 0\n---");
        assert_eq!(h, "---\na: 0\nb: 2\n---");
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("plain"), "plain");
        assert_eq!(quote("a: b"), "\"a: b\"");
        assert_eq!(quote(""), "\"\"");
    }
}
