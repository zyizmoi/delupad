//! Delupad's own files under `.delu/` that two devices can each have a version of with no
//! history between them, as when a device joins with an older copy of the library. Both
//! functions are pure functions of the bytes, so every device writes the same file.
//!
//! The shapes are written down here: this crate does not depend on `delu-doc` or
//! `delu-graph`, which write the files. A version that does not parse gives way to the
//! other one; where neither parses, theirs is taken. A version that says all the joined one
//! would is returned as it is, so nothing is uploaded for a change of layout.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::strategy::MergeStrategy;

/// A metadata shard, `{v, items: {id: {field: [value, stamp]}}}` (the older one file a
/// device also): for each item and field the later stamp, and at one stamp the larger
/// bytes. Fields of the file this does not know come from theirs.
fn stamped_union(ours: &str, theirs: &str) -> String {
    joined(ours, theirs, shard, |mine, out| {
        let Some(Value::Object(mine)) = mine.get("items") else {
            return;
        };
        let Value::Object(items) = out
            .entry("items")
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            return;
        };
        for (id, fields) in mine {
            let Some(fields) = fields.as_object() else {
                continue;
            };
            let Value::Object(into) = items
                .entry(id.as_str())
                .or_insert_with(|| Value::Object(Map::new()))
            else {
                continue;
            };
            for (name, field) in fields {
                if into.get(name).is_none_or(|held| later(field, held)) {
                    into.insert(name.clone(), field.clone());
                }
            }
        }
    })
}

/// The two versions of the file at `path`, joined by its `strategy`: a metadata file, or one
/// of the two that are lists of entries.
pub(crate) fn union(path: &str, strategy: MergeStrategy, ours: &str, theirs: &str) -> String {
    let json = Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if strategy == MergeStrategy::StampedUnion {
        stamped_union(ours, theirs)
    } else if json {
        places_union(ours, theirs)
    } else {
        order_union(ours, theirs)
    }
}

/// `.delu/graph/places.json`, `{aliases: {old: new}, tracked: {path: {id?, hash}}}`: the
/// entries of both, and theirs where both have one.
fn places_union(ours: &str, theirs: &str) -> String {
    joined(ours, theirs, places, |mine, out| {
        for part in ["aliases", "tracked"] {
            let Some(Value::Object(mine)) = mine.get(part) else {
                continue;
            };
            let Value::Object(into) = out.entry(part).or_insert_with(|| Value::Object(Map::new()))
            else {
                continue;
            };
            for (key, value) in mine {
                into.entry(key.as_str()).or_insert_with(|| value.clone());
            }
        }
    })
}

/// `.delu/folder-order`: theirs, then the lines of ours that it lacks.
fn order_union(ours: &str, theirs: &str) -> String {
    let mut held: BTreeSet<&str> = theirs.lines().map(str::trim).collect();
    held.insert("");
    let eol = if theirs.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut out = theirs.to_owned();
    for line in ours.lines() {
        if !held.insert(line.trim()) {
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(line);
        out.push_str(eol);
    }
    out
}

/// Reads both sides with `parse` and adds what only `ours` says to theirs with `add`.
fn joined(
    ours: &str,
    theirs: &str,
    parse: fn(&str) -> Option<Map<String, Value>>,
    add: impl Fn(&Map<String, Value>, &mut Map<String, Value>),
) -> String {
    match (parse(ours), parse(theirs)) {
        (Some(mine), Some(other)) => {
            let mut out = other.clone();
            add(&mine, &mut out);
            if out == other {
                theirs.to_owned()
            } else if out == mine {
                ours.to_owned()
            } else {
                // The layout the app writes.
                serde_json::to_string_pretty(&out).unwrap_or_else(|_| theirs.to_owned())
            }
        }
        (Some(_), None) => ours.to_owned(),
        (None, _) => theirs.to_owned(),
    }
}

/// Whether the field `[value, stamp]` wins over `held`.
fn later(field: &Value, held: &Value) -> bool {
    let key = |field: &Value| {
        (
            field.get(1).and_then(Value::as_u64),
            field.get(0).map(Value::to_string),
        )
    };
    key(field) > key(held)
}

/// A shard the app can read: it reads none of a file with one field out of shape.
fn shard(text: &str) -> Option<Map<String, Value>> {
    let Value::Object(file) = serde_json::from_str(text).ok()? else {
        return None;
    };
    file.get("v")?.as_u64()?;
    let field = |f: &Value| f.as_array().is_some_and(|f| f.len() == 2 && f[1].is_u64());
    let item = |i: &Value| i.as_object().is_some_and(|i| i.values().all(field));
    match file.get("items") {
        Some(items) if !items.as_object()?.values().all(item) => None,
        _ => Some(file),
    }
}

/// A places file the app can read, for the same reason.
fn places(text: &str) -> Option<Map<String, Value>> {
    let Value::Object(file) = serde_json::from_str(text).ok()? else {
        return None;
    };
    let alias = |to: &Value| to.is_string();
    let seen = |seen: &Value| {
        seen.get("hash").is_some_and(Value::is_u64)
            && seen
                .get("id")
                .is_none_or(|id| id.is_string() || id.is_null())
    };
    let whole = |part: &str, entry: &dyn Fn(&Value) -> bool| {
        file.get(part)
            .is_none_or(|part| part.as_object().is_some_and(|p| p.values().all(entry)))
    };
    (whole("aliases", &alias) && whole("tracked", &seen)).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn the_later_stamp_wins_both_ways_round() {
        let a =
            r#"{"v":1,"items":{"x":{"pinned":[true,5],"order":[1,9]},"y":{"path":["a.md",3]}}}"#;
        let b = r#"{"v":1,"items":{"x":{"pinned":[false,7],"order":[2,4]},"z":{"path":[null,3]}}}"#;
        let both = value(&stamped_union(a, b));
        assert_eq!(both, value(&stamped_union(b, a)));
        assert_eq!(
            both["items"],
            value(
                r#"{"x":{"pinned":[false,7],"order":[1,9]},"y":{"path":["a.md",3]},"z":{"path":[null,3]}}"#
            )
        );
        // At one stamp, the larger bytes, whichever side has them.
        let (low, high) = (
            r#"{"v":1,"items":{"x":{"path":["a",1]}}}"#,
            r#"{"v":1,"items":{"x":{"path":["b",1]}}}"#,
        );
        assert_eq!(stamped_union(low, high), high);
        assert_eq!(stamped_union(high, low), high);
    }

    #[test]
    fn a_version_that_says_it_all_is_returned_as_it_is() {
        let older = r#"{"v":1,"items":{"x":{"path":["a.md",1]}}}"#;
        let newer = "{\n  \"v\": 1,\n  \"items\": {\"x\": {\"path\": [\"b.md\", 2]}}\n}";
        assert_eq!(stamped_union(older, newer), newer);
        assert_eq!(stamped_union(newer, older), newer);
        // Joined again with either side, nothing changes.
        let other = r#"{"v":1,"items":{"y":{"path":["c.md",1]}}}"#;
        let both = stamped_union(newer, other);
        assert_eq!(stamped_union(&both, other), both);
        assert_eq!(stamped_union(newer, &both), both);
    }

    #[test]
    fn a_damaged_shard_gives_way() {
        let good = r#"{"v":1,"items":{"x":{"path":["a.md",1]}}}"#;
        let deep = "[".repeat(100_000);
        for bad in [
            "",
            "{",
            "[]",
            "{}",
            r#"{"v":1,"items":[]}"#,
            r#"{"v":1,"items":{"x":1}}"#,
            r#"{"v":1,"items":{"x":{"path":"a.md"}}}"#,
            r#"{"v":1,"items":{"x":{"path":["a.md",-1]}}}"#,
            r#"{"v":1,"items":{"x":{"path":["a.md",1e99]}}}"#,
            deep.as_str(),
        ] {
            assert_eq!(stamped_union(bad, good), good, "{bad:.60}");
            assert_eq!(stamped_union(good, bad), good, "{bad:.60}");
            assert_eq!(stamped_union("nothing", bad), bad, "neither parses: theirs");
        }
    }

    #[test]
    fn places_keep_both_and_theirs_where_both_have_one() {
        let ours = r#"{"aliases":{"a.md":"ours.md","b.md":"c.md"}}"#;
        let theirs = r#"{"aliases":{"a.md":"theirs.md"},"tracked":{"t.md":{"hash":1}}}"#;
        assert_eq!(
            value(&places_union(ours, theirs)),
            value(
                r#"{"aliases":{"a.md":"theirs.md","b.md":"c.md"},"tracked":{"t.md":{"hash":1}}}"#
            )
        );
        let bad = r#"{"aliases":{"a.md":7}}"#;
        assert_eq!(places_union(bad, theirs), theirs);
        assert_eq!(places_union(ours, bad), ours);
    }

    #[test]
    fn folder_order_is_theirs_then_our_own_lines() {
        assert_eq!(order_union("b\na\n", "a\nb\n"), "a\nb\n");
        assert_eq!(order_union("c\n\na\nc\n", "a\nb"), "a\nb\nc\n");
        assert_eq!(order_union("mine\n", "a\r\n"), "a\r\nmine\r\n");
        assert_eq!(order_union("mine\n", ""), "mine\n");
    }
}
