//! Two notes may carry one `delu-id` (a folder copied in the Finder), each with its own
//! comments. A move between folders that would put both under one id copies the moved note's log
//! under a new one, kept in `.delu/` only: the note's line follows at its next comment or
//! answer. The copy's comments still name the old id, and its recorded home is its note.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::Store;
use super::across::{read_move_records, sidecar_path};

/// Where the comments of one moving note go.
#[derive(Debug)]
pub(super) struct Carry {
    /// Its log here.
    pub(super) from: String,
    /// The id that log has there.
    pub(super) to: String,
    /// The note's path there.
    pub(super) home: String,
    /// The log there must say so: it is not under the note's own line, or two of these notes
    /// carry that line.
    pub(super) name_home: bool,
}

/// `text`, a comment log, as it is written to a log under `other_id`: without its homes, each
/// of which is true in one folder only.
pub fn carried_log(text: &str, other_id: bool) -> Cow<'_, str> {
    if !other_id {
        return Cow::Borrowed(text);
    }
    let home = |line: &&str| {
        serde_json::from_str::<serde_json::Value>(line).is_ok_and(|v| v["type"] == "home")
    };
    text.lines()
        .filter(|l| !home(l))
        .flat_map(|l| [l, "\n"])
        .collect::<String>()
        .into()
}

/// `text` with a line saying its note is at `rel`, later than any home it names.
pub(super) fn with_home(mut text: String, rel: &str) -> String {
    let now = crate::time::now_ms() as i64;
    let after = delu_annot::parse_jsonl(&text)
        .events
        .iter()
        .filter(|e| matches!(e, delu_annot::Event::Home { .. }))
        .map(|e| e.at().saturating_add(1))
        .max();
    let home = delu_annot::Event::Home {
        event_id: uuid::Uuid::new_v4().simple().to_string().into(),
        at: after.map_or(now, |a| a.max(now)),
        path: rel.to_string(),
    };
    if let Ok(line) = delu_annot::to_jsonl(&[home]) {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
    }
    text
}

fn new_log_id() -> String {
    delu_ports::ulid(crate::time::now_ms(), uuid::Uuid::new_v4().as_u128())
}

impl Store {
    /// The comment logs that go with `moving` (each note's entry and its path in `to`), by
    /// entry. A note with no id has none, and so has a copy whose line names another note's log.
    pub(super) fn comment_carries(
        &self,
        to: &Store,
        moving: &[(&str, &str)],
    ) -> HashMap<String, Carry> {
        let mut notes: Vec<(&str, String, String, &str)> = moving
            .iter()
            .filter_map(|&(k, there)| {
                let line = self.delu_id_of(k)?;
                let rel = &self.index.get(k)?.rel;
                let from = match self.copy_of(&line, rel) {
                    Some(copy) => copy,
                    None if self.log_is_anothers(&line, rel) => return None,
                    None => line.clone(),
                };
                Some((k, line, from, there))
            })
            .collect();
        if notes.is_empty() {
            return HashMap::new();
        }
        // The one whose log is under its own line keeps that id; a copy's makes way.
        notes.sort_by_key(|(_, line, from, _)| line != from);
        let theirs = to.carried_ids();
        let mut out: HashMap<String, Carry> = HashMap::new();
        for (k, line, from, there) in &notes {
            let taken = theirs.as_ref().is_none_or(|t| t.contains(line))
                || out.values().any(|c| c.to == *line);
            let id = match out.values().find(|c| c.from == *from) {
                Some(c) => c.to.clone(),
                None if taken => new_log_id(),
                None => line.clone(),
            };
            let shared = notes.iter().filter(|n| n.1 == *line).count() > 1;
            out.insert(
                k.to_string(),
                Carry {
                    name_home: id != *line || shared,
                    from: from.clone(),
                    to: id,
                    home: there.to_string(),
                },
            );
        }
        out
    }

    /// The `delu-id` of every page here, those not read yet read now: `None` when one cannot be
    /// read, for it may be any note.
    fn carried_ids(&self) -> Option<HashSet<String>> {
        let mut out = HashSet::new();
        for (k, c) in &self.index {
            if c.folder.is_some() || c.local() || !c.kind.is_doc() {
                continue;
            }
            let id = match self.cached_note_id(k) {
                Some(id) => id,
                None => delu_md::identity_note_id(&String::from_utf8_lossy(
                    &crate::vfs::read(self.path(k)).ok()?,
                )),
            };
            out.extend(id.or_else(|| self.reserved_ids.get(k).cloned()));
        }
        Some(out)
    }

    fn events_of(&self, id: &str) -> Vec<delu_annot::Event> {
        crate::vfs::read_to_string(sidecar_path(&self.top_dir, "annotations", id, ".jsonl"))
            .map(|t| delu_annot::parse_jsonl(&t).events)
            .unwrap_or_default()
    }

    /// The log the note at `rel`, whose line says `line`, has under an id of its own: an earlier
    /// move copied it past a namesake. Its comments name `line`, its home is this note, and
    /// nothing has moved it on since.
    fn copy_of(&self, line: &str, rel: &str) -> Option<String> {
        let mut at_home: Vec<&String> = self
            .log_homes
            .iter()
            .filter(|(id, home)| *id != line && home.replace('\\', "/") == rel)
            .map(|(id, _)| id)
            .collect();
        if at_home.is_empty() {
            return None;
        }
        at_home.sort_unstable();
        let gone = read_move_records(&self.top_dir);
        at_home
            .into_iter()
            .find(|id| {
                let events = self.events_of(id);
                !gone.iter().any(|r| r.did == **id)
                    && delu_annot::home_path(&events) == Some(rel)
                    && events.iter().any(|e| {
                        matches!(e, delu_annot::Event::Created { annotation, .. }
                            if annotation.note_id.as_str() == line)
                    })
            })
            .cloned()
    }

    /// Another page here with the line `line` is where that log says its note is: the log is
    /// that one's, not the note's at `rel`.
    fn log_is_anothers(&self, line: &str, rel: &str) -> bool {
        let events = self.events_of(line);
        let Some(home) = delu_annot::home_path(&events).map(|h| h.replace('\\', "/")) else {
            return false;
        };
        home != rel
            && self.index.iter().any(|(k, c)| {
                c.folder.is_none() && c.rel == home && self.delu_id_of(k).as_deref() == Some(line)
            })
    }
}
