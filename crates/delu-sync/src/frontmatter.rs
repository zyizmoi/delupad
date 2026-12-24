//! Key-wise three-way merge of YAML frontmatter.

use delu_md::{Eol, NoteLayout, frontmatter_get_list};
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
pub(crate) struct Entry<'a> {
    pub(crate) key: &'a str,
    pub(crate) text: &'a str,
    /// The EOL of the line before this entry: what a line without its own ending uses.
    pub(crate) eol: Eol,
}

pub(crate) fn entries(raw: &str, open_eol: Eol) -> Vec<Entry<'_>> {
    let mut out: Vec<Entry<'_>> = Vec::new();
    let mut start = 0;
    let mut key = "";
    let mut pos = 0;
    for line in raw.split_inclusive('\n') {
        if is_key_line(line) {
            if pos > start {
                out.push(Entry {
                    key,
                    text: raw.get(start..pos).unwrap_or_default(),
                    eol: entry_eol(raw, start, open_eol),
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
            eol: entry_eol(raw, start, open_eol),
        });
    }
    out
}

/// Whether `line` of a front matter block starts a property.
pub(crate) fn is_key_line(line: &str) -> bool {
    let first = line.chars().next();
    first.is_some_and(|c| !c.is_whitespace() && c != '-' && c != '#') && line.contains(':')
}

/// The EOL of the line ending just before `start`, else the block's opening EOL.
fn entry_eol(raw: &str, start: usize, open_eol: Eol) -> Eol {
    Eol::before(raw, start).unwrap_or(open_eol)
}

fn find<'a>(es: &'a [Entry<'a>], key: &str) -> Option<&'a Entry<'a>> {
    es.iter().find(|e| e.key == key)
}

/// One entry's bytes, with a final EOL added only when the line lacks its own.
fn push_entry(body: &mut String, e: &Entry<'_>) {
    body.push_str(e.text);
    if !e.text.ends_with('\n') {
        body.push_str(e.eol.as_str());
    }
}

fn list_of(entry: &Entry<'_>) -> Option<Vec<String>> {
    let (key, rest) = entry.text.split_once(':')?;
    let value = rest.lines().next().unwrap_or_default().trim();
    // A plain scalar is not a list, even though the list reader would wrap it in one.
    if !(value.is_empty() || value.starts_with(['[', '#'])) {
        return None;
    }
    let key = key.trim();
    frontmatter_get_list(
        &format!("---\n{}---\n", entry.text.replace("\r\n", "\n")),
        key,
    )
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

/// Merges two list-valued entries item by item with counts: adds from both
/// sides, removals from either, duplicates kept as many times as both sides kept them.
fn merge_list(
    key: &str,
    base: Option<&Entry<'_>>,
    ours: &Entry<'_>,
    theirs: &Entry<'_>,
) -> Option<String> {
    let eol = ours.eol.as_str();
    let base_items = match base {
        Some(b) => list_of(b)?,
        None => Vec::new(),
    };
    let (o, t) = (list_of(ours)?, list_of(theirs)?);
    // Order (§3.6): base items in base order that neither side removed, then each
    // side's additions in that side's order. Sides arrive in device-name order
    // (canonicalised in merge_markdown), so the written list is the same either
    // way round the caller passed them. A side's reordering of base items is
    // discarded (§3.6).
    let count = |list: &[String], item: &String| list.iter().filter(|i| *i == item).count();
    let mut merged: Vec<&String> = Vec::new();
    let mut seen: Vec<&String> = Vec::new();
    for i in &base_items {
        if seen.contains(&i) {
            continue;
        }
        seen.push(i);
        let keep = count(&o, i).min(count(&t, i)).min(count(&base_items, i));
        for _ in 0..keep {
            merged.push(i);
        }
    }
    let mut additions: Vec<&String> = Vec::new();
    for i in o.iter().chain(t.iter()) {
        if !additions.contains(&i) {
            additions.push(i);
        }
    }
    for i in additions {
        let base_n = count(&base_items, i);
        let extra = count(&o, i)
            .saturating_sub(base_n)
            .max(count(&t, i).saturating_sub(base_n));
        if extra == 0 {
            continue;
        }
        let have = merged.iter().filter(|m| *m == &i).count();
        for _ in have..base_n + extra {
            merged.push(i);
        }
    }
    let inline = ours
        .text
        .split_once(':')
        .is_some_and(|(_, v)| v.trim_start().starts_with('['));
    let mut out = String::new();
    if merged.is_empty() || inline {
        let items: Vec<String> = merged.iter().map(|i| quote(i)).collect();
        let _ = write!(out, "{key}: [{}]{eol}", items.join(", "));
    } else {
        let indent: String = ours
            .text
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

fn head_of(f: Option<Fm<'_>>) -> Option<&str> {
    f.map(|f| f.head)
}

fn open_eol(layout: &NoteLayout<'_>) -> Eol {
    layout.front_matter.as_ref().map_or(Eol::Lf, |f| f.open_eol)
}

fn raw_of<'a>(f: Option<Fm<'a>>, layout: &NoteLayout<'a>) -> Vec<Entry<'a>> {
    entries(f.map_or("", |f| f.raw), open_eol(layout))
}

/// Merges frontmatter key by key. Returns the merged block (`None` for no frontmatter) and the
/// properties that could not be merged. The block's fences use the opening EOL of `ours`.
pub(crate) fn merge(
    base: Option<Fm<'_>>,
    base_layout: &NoteLayout<'_>,
    ours: Option<Fm<'_>>,
    ours_layout: &NoteLayout<'_>,
    theirs: Option<Fm<'_>>,
    theirs_layout: &NoteLayout<'_>,
) -> (Option<String>, Vec<KeyConflict>) {
    let heads = head_of;
    let keep = |f: Option<Fm<'_>>| (heads(f).map(str::to_string), Vec::new());
    if heads(ours) == heads(theirs) || heads(theirs) == heads(base) {
        return keep(ours);
    }
    if heads(ours) == heads(base) {
        return keep(theirs);
    }
    let (be, oe, te) = (
        raw_of(base, base_layout),
        raw_of(ours, ours_layout),
        raw_of(theirs, theirs_layout),
    );
    let mut keys: Vec<&str> = Vec::new();
    for e in oe.iter().chain(te.iter()) {
        if !keys.contains(&e.key) {
            keys.push(e.key);
        }
    }
    let (mut body, mut conflicts) = (String::new(), Vec::new());
    for key in keys {
        let (b, o, t) = (find(&be, key), find(&oe, key), find(&te, key));
        // A duplicated key is one whole unit: merging key by key would write the
        // first entry twice and drop the second (B10 C03-04). Keep every entry of
        // ours for the key (theirs when ours deleted it) and report the conflict
        // with all sides' entries for the key.
        let dup = [&be, &oe, &te]
            .iter()
            .any(|es| es.iter().filter(|e| e.key == key).count() > 1);
        if dup {
            let all = |es: &[Entry<'_>]| {
                es.iter()
                    .filter(|e| e.key == key)
                    .map(|e| e.text.trim_end())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            conflicts.push(KeyConflict {
                key: key.to_string(),
                base: all(&be),
                ours: all(&oe),
                theirs: all(&te),
            });
            let keep: &[Entry<'_>] = if oe.iter().any(|e| e.key == key) {
                &oe
            } else {
                &te
            };
            for e in keep.iter().filter(|e| e.key == key) {
                push_entry(&mut body, e);
            }
            continue;
        }
        let (bt, ot, tt) = (b.map(|e| e.text), o.map(|e| e.text), t.map(|e| e.text));
        let chosen = if ot == tt || tt == bt {
            o
        } else if ot == bt {
            t
        } else {
            match (o, t) {
                (Some(o), Some(t)) => {
                    if let Some(m) = merge_list(key, b, o, t) {
                        body.push_str(&m);
                    } else {
                        conflicts.push(KeyConflict {
                            key: key.to_string(),
                            base: b.map_or("", |e| e.text).trim_end().to_string(),
                            ours: o.text.trim_end().to_string(),
                            theirs: t.text.trim_end().to_string(),
                        });
                        push_entry(&mut body, o);
                    }
                    continue;
                }
                // One side deleted the key, the other changed it: keep the change.
                (o, t) => o.or(t),
            }
        };
        if let Some(entry) = chosen {
            push_entry(&mut body, entry);
        }
    }
    let eol = open_eol(ours_layout).as_str();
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
        let (lb, lo, lt) = (
            delu_md::locate(base),
            delu_md::locate(ours),
            delu_md::locate(theirs),
        );
        let (head, conflicts) = merge(
            Some(fm(base)),
            &lb,
            Some(fm(ours)),
            &lo,
            Some(fm(theirs)),
            &lt,
        );
        (head.unwrap_or_default(), conflicts.len())
    }

    #[test]
    fn splits_entries() {
        let es = entries("# c\ntitle: x\ntags:\n  - a\n  - b\nn: 1\n", Eol::Lf);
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
