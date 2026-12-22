//! Repair planning over a whole library snapshot: pure, total, and done
//! before anything is applied. The caller reads every note and every log
//! off the window thread; if any read failed it does not call this at
//! all, so a plan is only ever made with full knowledge. Applying a plan
//! (in the bridge) appends events and assigns ids in the mirror; until
//! then the app shows the old state, never a wrong attachment. No
//! action writes a note file (Constitution, Article 7).

use std::collections::{BTreeMap, HashMap};

use delu_annot::{Anchor, Annotation, AnnotationId, NoteId, State};
use delu_ports::VaultPath;

/// One note of the snapshot: its path and its full text.
#[derive(Debug, Clone)]
pub struct NoteSnapshot {
    /// Where the note lives (library-relative).
    pub path: VaultPath,
    /// The note's text as read from its file.
    pub text: String,
    /// The file's modification time, seconds (ordering only: the older
    /// file keeps a contested id; 0 when unknown).
    pub modified: u64,
}

/// One annotation log of the snapshot: its id and its raw lines.
#[derive(Debug, Clone)]
pub struct LogSnapshot {
    /// The log's note id (its file name under `.delu/annotations/`).
    pub id: NoteId,
    /// The log file's text.
    pub text: String,
    /// The recorded home passed the evidence check (same file, same
    /// text, or a telling quote still in the note there) when this
    /// snapshot was taken. A home that fails it does not count as the
    /// keeper in duplicate ownership or adoption: a path alone never
    /// proves a note is the same note.
    pub home_ok: bool,
    /// The log's note was seen deleted, trashed or replaced while the app
    /// ran. Its cards are never adopted or moved by quotes in this pass:
    /// only the restored note (same whole text) or the same file may bring
    /// them back, and that is decided before a plan is made.
    pub gone: bool,
}

/// One thing the apply step does. Actions are independent except that a
/// `MoveCard` may rely on an `AssignDeluId` for its target (emitted
/// earlier) and a `Reattach` after a move targets the new log.
#[derive(Debug, Clone, PartialEq)]
pub enum RepairAction {
    /// Give this note this `delu-id:` in the mirror (adoption, or a
    /// deterministic mint for a move target that has none). The line
    /// reaches the file only with the person's own action in the note
    /// (Constitution, Article 7) — planning never writes files.
    AssignDeluId {
        /// The note to give the id.
        path: VaultPath,
        /// The id to give.
        id: NoteId,
    },
    /// Append a `Home` event to this log recording `path` as its home
    /// (adoption, a settled duplicate, or a lone carrier re-homed).
    RecordHome {
        /// The log to append to.
        log: NoteId,
        /// The path recorded as home.
        path: VaultPath,
    },
    /// Take this note's `delu-id:` away in the mirror (it shares the id
    /// with the keeper; its cards, if any are its own, moved by quote
    /// first). The file's line is never removed by the app; ownership
    /// is decided in `.delu` until the person's own action there
    /// writes the note's own line.
    StripDeluId {
        /// The note to take the id from (in the mirror).
        path: VaultPath,
    },
    /// Move one card to another note's log (append-only at apply). The
    /// annotation already carries the target `note_id`.
    MoveCard {
        /// The annotation as folded, with `note_id` set to the target.
        annotation: Box<Annotation>,
        /// The log it leaves.
        from: NoteId,
        /// The log it joins.
        to: NoteId,
    },
    /// Re-attach a card in its own log onto this anchor (its quote is
    /// back in the note; a Detached from a wrong re-anchor is undone).
    Reattach {
        /// The log holding the card.
        log: NoteId,
        /// The card.
        id: AnnotationId,
        /// Where its quote now sits in that note.
        anchor: Anchor,
    },
}

/// What one planning pass over a complete snapshot decided. Empty when
/// the library is healthy.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RepairPlan {
    /// The actions, in apply order.
    pub actions: Vec<RepairAction>,
}

impl RepairPlan {
    /// True when there is nothing to do.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}

/// The note's owner as the index names it: the modern `delu-id:` line,
/// else the legacy beta.2 `id:` (`delu_md::identity_note_id`). The
/// planner must ask this same question as the index, or a beta.2 note
/// looks ownerless to the plan while the rest of the app knows its log.
fn delu_id(text: &str) -> Option<NoteId> {
    delu_md::identity_note_id(text).map(NoteId::new)
}

/// The deterministic mint for a move into `home` from log `source`:
/// identical on every device repairing the same synced library, so the
/// splices converge instead of conflicting.
fn move_mint(source: &NoteId, home: &VaultPath) -> NoteId {
    NoteId::new(format!(
        "mv-{:016x}",
        crate::hash::fnv1a64(format!("{}\n{}", source.as_str(), home.as_str()).as_bytes())
    ))
}

/// Plans repairs over a complete snapshot (every note and every log of
/// the library read successfully — the caller guarantees this).
///
/// Rules, all by quoted text:
/// - notes sharing one `delu-id:`: the recorded home carrier keeps it,
///   always; else a unique holder of the log's quoted words; else the
///   older file; else a copy name (`x copy`, `x copy 2`, `x (1)`,
///   `x - Copy`) loses to its base name; else path order. The others
///   lose the line.
/// - a held log: a card whose words live in exactly one other note moves
///   there (that note's own id, minted deterministically when it has
///   none); a card in several notes stays and is never attached through
///   another card; a Detached card whose words are back in its holder
///   re-attaches there.
/// - an orphan log (no note carries its id): adopted by the home of its
///   earliest single-home card only when every card's words live in that
///   one note; otherwise its single-home cards move out under their own
///   notes' ids and the rest stays in the orphan log, unattached.
#[must_use]
pub fn plan_repairs(notes: &[NoteSnapshot], logs: &[LogSnapshot]) -> RepairPlan {
    let mut ctx = PlanCtx::new(notes);
    // A gone log names no owner and must not choose one for others: its
    // quotes may be all that is left of a deleted note.
    let live: Vec<&LogSnapshot> = logs.iter().filter(|l| !l.gone).collect();
    ctx.plan_duplicates(&live);
    for log in logs {
        if !log.gone && delu_md::is_safe_note_id(log.id.as_str()) {
            let events = delu_annot::parse_jsonl(&log.text).events;
            let anns = delu_annot::fold(&events);
            let raw_home = delu_annot::home_path(&events).map(str::to_owned);
            // A recorded home that fails evidence counts nowhere: when
            // the home note is right there in this library, the log is
            // not adopted to any note by this plan — it stays untouched
            // on disk until its note proves itself again. (A home that
            // is not among these notes moved away: the log follows by
            // quote/line as before; a log with no home at all — beta.2 —
            // adopts by quote below.)
            if raw_home.is_some()
                && !log.home_ok
                && notes
                    .iter()
                    .any(|n| Some(n.path.as_str()) == raw_home.as_deref())
            {
                continue;
            }
            let home = if log.home_ok { raw_home } else { None };
            ctx.plan_log(&log.id, &anns, home.as_deref());
        }
    }
    ctx.finish()
}

/// True for Finder/Explorer copy names: `x copy`, `x copy 2`, `x (1)`,
/// `x - Copy`, `x - Copy (2)` (the `.md` suffix is already off).
fn is_copy_name(path: &VaultPath) -> bool {
    let stem = path
        .as_str()
        .rsplit('/')
        .next()
        .unwrap_or(path.as_str())
        .strip_suffix(".md")
        .unwrap_or(path.as_str());
    let mut s = stem;
    let mut paren_copy = false;
    if let Some(i) = s.rfind(" (")
        && s.ends_with(')')
        && !s[i + 2..s.len() - 1].is_empty()
        && s[i + 2..s.len() - 1].chars().all(|c| c.is_ascii_digit())
    {
        // `x (1)` is itself a copy shape, with or without a word before it.
        paren_copy = true;
        s = &s[..i];
    }
    if paren_copy {
        return true;
    }
    if s.starts_with("Copy of ") {
        return true;
    }
    let trimmed = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let trimmed = trimmed.trim_end();
    trimmed.ends_with(" copy")
        || trimmed.ends_with(" Copy")
        || trimmed.ends_with(" - Copy")
        || trimmed.ends_with(" - copy")
}

/// Path equality for home matching: exact, then Unicode-normalised
/// (macOS hands out decomposed names), then case-insensitive when the
/// caller verified uniqueness.
fn path_eq(a: &str, b: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    a == b || a.nfc().collect::<String>() == b.nfc().collect::<String>()
}

/// The group member at the recorded home `home`, if it is among them:
/// exact/normalised match first, else a unique case-insensitive match.
fn home_carrier<'a>(group: &[&'a NoteSnapshot], home: Option<&str>) -> Option<&'a NoteSnapshot> {
    let home = home?;
    group
        .iter()
        .find(|n| path_eq(n.path.as_str(), home))
        .copied()
        .or_else(|| {
            let matches: Vec<&NoteSnapshot> = group
                .iter()
                .filter(|n| n.path.as_str().eq_ignore_ascii_case(home))
                .copied()
                .collect();
            match matches.as_slice() {
                [only] => Some(*only),
                _ => None,
            }
        })
}

/// Who keeps a duplicated id among `group` (all carrying it): the
/// recorded home carrier first, always; then a unique holder of every
/// quoted word; then the older file; then a non-copy name; then path.
fn dup_keeper<'a>(
    group: &[&'a NoteSnapshot],
    quotes: &[String],
    home: Option<&str>,
) -> &'a NoteSnapshot {
    if let Some(n) = home_carrier(group, home) {
        return n;
    }
    let holders: Vec<&NoteSnapshot> = group
        .iter()
        .filter(|n| {
            !quotes.is_empty()
                && quotes
                    .iter()
                    .all(|q| !delu_annot::quote_spans(&n.text, q).is_empty())
        })
        .copied()
        .collect();
    if let [only] = holders.as_slice() {
        return only;
    }
    group
        .iter()
        .min_by_key(|n| (n.modified, is_copy_name(&n.path), n.path.as_str()))
        .copied()
        .unwrap_or(group[0])
}

struct PlanCtx<'a> {
    notes: &'a [NoteSnapshot],
    by_path: BTreeMap<&'a VaultPath, &'a NoteSnapshot>,
    cache: HashMap<String, Vec<VaultPath>>,
    keepers: HashMap<NoteId, VaultPath>,
    stripped: Vec<VaultPath>,
    assigned: HashMap<VaultPath, NoteId>,
    actions: Vec<RepairAction>,
    dup_ids: std::collections::HashSet<NoteId>,
}

impl<'a> PlanCtx<'a> {
    fn new(notes: &'a [NoteSnapshot]) -> Self {
        Self {
            by_path: notes.iter().map(|n| (&n.path, n)).collect(),
            notes,
            cache: HashMap::new(),
            keepers: HashMap::new(),
            stripped: Vec::new(),
            assigned: HashMap::new(),
            actions: Vec::new(),
            dup_ids: std::collections::HashSet::new(),
        }
    }

    fn finish(mut self) -> RepairPlan {
        // Strips last, minus any note an Assign already overwrote.
        let stripped = std::mem::take(&mut self.stripped);
        for path in stripped {
            if !self.assigned.contains_key(&path) {
                self.actions.push(RepairAction::StripDeluId { path });
            }
        }
        RepairPlan {
            actions: self.actions,
        }
    }

    /// Homes of `exact`, stopping at two (none/one/many is all the
    /// planner distinguishes), cached per pass.
    fn homes(&mut self, exact: &str) -> Vec<VaultPath> {
        if exact.is_empty() {
            return Vec::new();
        }
        if let Some(hit) = self.cache.get(exact) {
            return hit.clone();
        }
        let mut out = Vec::new();
        for n in self.notes {
            if !delu_annot::quote_spans(&n.text, exact).is_empty() {
                out.push(n.path.clone());
                if out.len() == 2 {
                    break;
                }
            }
        }
        self.cache.insert(exact.to_owned(), out.clone());
        out
    }

    fn single_home(&mut self, exact: &str) -> Option<VaultPath> {
        match self.homes(exact).as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        }
    }

    fn plan_duplicates(&mut self, logs: &[&LogSnapshot]) {
        let mut by_id: BTreeMap<NoteId, Vec<&NoteSnapshot>> = BTreeMap::new();
        for n in self.notes {
            if let Some(id) = delu_id(&n.text) {
                by_id.entry(id).or_default().push(n);
            }
        }
        for (id, group) in &by_id {
            if group.len() < 2 {
                if let Some(only) = group.first() {
                    self.keepers.insert(id.clone(), only.path.clone());
                }
                continue;
            }
            self.dup_ids.insert(id.clone());
            let mut quotes: Vec<String> = Vec::new();
            let mut recorded_home: Option<String> = None;
            for l in logs.iter().copied().filter(|l| &l.id == id) {
                let events = delu_annot::parse_jsonl(&l.text).events;
                if l.home_ok
                    && let Some(h) = delu_annot::home_path(&events)
                {
                    recorded_home = Some(h.to_owned());
                }
                quotes.extend(events.into_iter().filter_map(|e| match e {
                    delu_annot::Event::Created { annotation, .. }
                        if !annotation.anchor.exact.is_empty() =>
                    {
                        Some(annotation.anchor.exact)
                    }
                    _ => None,
                }));
            }
            let keeper = dup_keeper(group, &quotes, recorded_home.as_deref());
            if recorded_home.as_deref() != Some(keeper.path.as_str()) {
                self.actions.push(RepairAction::RecordHome {
                    log: id.clone(),
                    path: keeper.path.clone(),
                });
            }
            self.keepers.insert(id.clone(), keeper.path.clone());
            for n in group {
                if n.path != keeper.path && !delu_md::frontmatter_broken(&n.text) {
                    self.stripped.push(n.path.clone());
                }
            }
        }
    }

    /// The id cards moving into `home` belong under: its own delu-id, or
    /// a deterministic mint (an `AssignDeluId` emitted once).
    fn target_for(&mut self, source: &NoteId, home: &VaultPath) -> NoteId {
        if let Some(id) = self
            .by_path
            .get(home)
            .and_then(|n| delu_id(&n.text))
            .filter(|_| !self.stripped.contains(home))
        {
            return id;
        }
        if let Some(id) = self.assigned.get(home) {
            return id.clone();
        }
        let id = move_mint(source, home);
        self.assigned.insert(home.clone(), id.clone());
        self.actions.push(RepairAction::AssignDeluId {
            path: home.clone(),
            id: id.clone(),
        });
        id
    }

    fn reattach_action(&mut self, log: &NoteId, a: &Annotation, text: &str) {
        // Detached: re-attach onto the quote as it now sits.
        // Stale: only the false shape (surrounding block unchanged, so
        // the stored block hash still matches at exactly one occurrence)
        // re-attaches to Open; a legitimately stale card keeps its state
        // and hash.
        let exact = &a.anchor.exact;
        let occurrences = delu_annot::quote_spans(text, exact);
        let pick: Option<(usize, usize)> = match a.state {
            State::Detached => occurrences.first().copied(),
            State::Stale => {
                let hits: Vec<(usize, usize)> = match &a.anchor.block_hash {
                    Some(stored) => occurrences
                        .iter()
                        .copied()
                        .filter(|&(pos, _)| delu_annot::same_block(stored, text, pos))
                        .collect(),
                    None => Vec::new(),
                };
                match hits.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some((start, end)) = pick else { return };
        let anchor = Anchor::from_range(text, start, end);
        self.actions.push(RepairAction::Reattach {
            log: log.clone(),
            id: a.id.clone(),
            anchor,
        });
    }

    fn plan_log(&mut self, id: &NoteId, anns: &[Annotation], recorded_home: Option<&str>) {
        if anns.is_empty() {
            return;
        }
        let holder = self.keepers.get(id).cloned();
        let adopted: Option<VaultPath> = if holder.is_none() {
            let keeper = anns
                .iter()
                .filter_map(|a| self.single_home(&a.anchor.exact).map(|p| (a.created_at, p)))
                .min_by_key(|(at, _)| *at)
                .map(|(_, p)| p);
            keeper.filter(|k| {
                // Adopt only a clean log: every card's words live in the
                // keeper (a multi-home card must not attach through
                // adoption by another card), and the keeper has no
                // delu-id of its own to keep.
                self.by_path
                    .get(k)
                    .is_some_and(|n| delu_id(&n.text).is_none())
                    && anns
                        .iter()
                        .all(|a| self.single_home(&a.anchor.exact).as_ref() == Some(k))
            })
        } else {
            None
        };
        if let Some(k) = &adopted {
            self.assigned.insert(k.clone(), id.clone());
            self.actions.push(RepairAction::AssignDeluId {
                path: k.clone(),
                id: id.clone(),
            });
            self.actions.push(RepairAction::RecordHome {
                log: id.clone(),
                path: k.clone(),
            });
        } else if let Some(h) = &holder
            && !self.dup_ids.contains(id)
            && !recorded_home.is_some_and(|hp| path_eq(hp, h.as_str()))
        {
            // A lone carrier whose log records a different (or no) home:
            // it becomes the home, once.
            self.actions.push(RepairAction::RecordHome {
                log: id.clone(),
                path: h.clone(),
            });
        }
        let keeper: Option<VaultPath> = holder.clone().or_else(|| adopted.clone());
        // The keeper holds this log only as its holder or by adoption;
        // an earliest-home keeper of an unadopted orphan log does not.
        let keeper_holds_log = holder.is_some() || adopted.is_some();
        let keeper_text: Option<String> = keeper
            .as_ref()
            .and_then(|k| self.by_path.get(k))
            .map(|n| n.text.clone());
        // The recorded home, still a carrier, keeps its cards where they
        // are whatever their words now live in: Detached/Stale there is
        // the person's own edit showing, never a move to a copy.
        let keeper_is_home = keeper_holds_log
            && keeper.as_ref().is_some_and(|k| {
                recorded_home.is_some_and(|hp| {
                    path_eq(hp, k.as_str()) || hp.eq_ignore_ascii_case(k.as_str())
                })
            });
        for a in anns {
            let exact = a.anchor.exact.as_str();
            if exact.is_empty() {
                continue;
            }
            if keeper_is_home
                && let Some(text) = &keeper_text
                && !delu_annot::quote_spans(text, exact).is_empty()
            {
                self.reattach_action(id, a, text);
                continue;
            }
            if keeper_is_home {
                continue;
            }
            if keeper_holds_log
                && let Some(text) = &keeper_text
                && !delu_annot::quote_spans(text, exact).is_empty()
            {
                self.reattach_action(id, a, text);
                continue;
            }
            let Some(home) = self.single_home(exact) else {
                continue;
            };
            if Some(&home) == keeper.as_ref() {
                continue;
            }
            if self
                .by_path
                .get(&home)
                .is_some_and(|n| delu_md::frontmatter_broken(&n.text))
            {
                continue;
            }
            let to = self.target_for(id, &home);
            let mut moved = a.clone();
            moved.note_id.clone_from(&to);
            self.actions.push(RepairAction::MoveCard {
                annotation: Box::new(moved),
                from: id.clone(),
                to: to.clone(),
            });
            if let Some(home_text) = self.by_path.get(&home).map(|n| n.text.as_str()) {
                self.reattach_action(&to, a, home_text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample library's notes (the beta.2 sample the reader tests build:
    /// two `id:` ULIDs and a never-opened note), plus the modern, person-key,
    /// both-lines and neither shapes. The planner and the index must name the
    /// same owner for every one: when they disagree, a repair treats a note
    /// the rest of the app knows as a log's owner as ownerless and moves its
    /// cards away.
    #[test]
    fn the_planner_and_the_index_name_the_same_owner_for_the_sample_library() {
        let notes = [
            "---\nid: 01M9XPQR080009Q59WX2PSCK01\n---\n# Defence\n\nPick the dull tool and keep it for ten years. See [[Why I quit]].\n",
            "---\nid: 01M9XPQR080009Q59WX2PSCK02\ncreated: 2026-09-19\n---\n# Why I quit\n\nI kept the tool for six weeks.\n",
            "---\nid: 01M9XPQR080009Q59WX2PSCK03\n---\n# Third\n\nEveryone hates parking here too.\n",
            "---\ndelu-id: 01M9XPQR080009Q59WX2PSCK04\n---\n# Modern\n\nA modern line.\n",
            "---\nid: my-note-1\n---\n# Person\n\nA person's own key is not identity.\n",
            "---\nid: 01M9XPQR080009Q59WX2PSCK05\ndelu-id: 01M9XPQR080009Q59WX2PSCK06\n---\n# Both\n\nThe modern line wins.\n",
            "---\n---\n# Neither\n\nNo identity.\n",
        ];
        for text in notes {
            assert_eq!(
                delu_id(text),
                crate::index::own_id(text),
                "planner and index disagree on: {text:?}"
            );
        }
    }

    /// A comment anchored on a line break as `<br>` finds its note, saved with a backslash.
    #[test]
    fn a_lost_comment_across_a_break_finds_its_note() {
        let notes = vec![NoteSnapshot {
            path: VaultPath::new("Rent.md").unwrap(),
            text: "# Rent\n\nRent is the bill.\\\nNobody checks.\n".into(),
            modified: 0,
        }];
        let logs = vec![LogSnapshot {
            id: NoteId::new("01M9XPQR080009Q59WX2PSCK09"),
            text: concat!(
                r#"{"type":"created","event_id":"EV01","at":1,"annotation":{"id":"AN01","#,
                r#""note_id":"01M9XPQR080009Q59WX2PSCK09","kind":"comment","by":"user","#,
                r#""anchor":{"exact":"bill.<br>Nobody","prefix":"","suffix":"","start":0,"end":15},"#,
                r#""title":"t","body":"b","severity":"low","state":"detached","replies":[],"#,
                r#""at":1,"updated_at":1}}"#,
                "\n"
            )
            .into(),
            home_ok: false,
            gone: false,
        }];
        let plan = plan_repairs(&notes, &logs);
        let found = plan.actions.iter().find_map(|a| match a {
            RepairAction::Reattach { anchor, .. } => Some(anchor.exact.as_str()),
            _ => None,
        });
        assert_eq!(found, Some("bill.\\\nNobody"), "{plan:?}");
    }

    /// A beta.2 note owns its log by the legacy `id:` line: even when one of
    /// its cards quotes words another note shares (so adoption could not be
    /// clean), the plan must not move its other card away.
    #[test]
    fn a_beta2_owner_keeps_both_of_its_cards() {
        let id = "01M9XPQR080009Q59WX2PSCK01";
        let shared = "Everyone hates parking in this town.";
        let unique = "Parking quotas are the reason trams lose.";
        let notes = vec![
            NoteSnapshot {
                path: VaultPath::new("Cars.md").unwrap(),
                text: format!("---\nid: {id}\n---\n# Cars\n\n{shared}\n\n{unique}\n"),
                modified: 0,
            },
            NoteSnapshot {
                path: VaultPath::new("Other.md").unwrap(),
                text: format!("---\nid: 01M9XPQR080009Q59WX2PSCK02\n---\n# Other\n\n{shared}\n"),
                modified: 0,
            },
        ];
        let card = |n: u32, kind: &str, by: &str, exact: &str| {
            format!(
                r#"{{"type":"created","event_id":"EV{n:02}","at":{n},"annotation":{{"id":"AN{n:02}","note_id":"{id}","kind":"{kind}","by":"{by}","model":"mock","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":0,"end":{len}}},"title":"t","body":"b","severity":"low","state":"open","replies":[],"at":{n},"updated_at":{n}}}}}"#,
                len = exact.chars().count()
            )
        };
        let logs = vec![LogSnapshot {
            id: NoteId::new(id),
            text: format!(
                "{}\n{}\n",
                card(1, "comment", "user", shared),
                card(2, "contradiction", "ai", unique)
            ),
            home_ok: false,
            gone: false,
        }];
        let plan = plan_repairs(&notes, &logs);
        assert!(
            !plan
                .actions
                .iter()
                .any(|a| matches!(a, RepairAction::MoveCard { .. })),
            "the owner's cards stay: {plan:?}"
        );
    }
}
