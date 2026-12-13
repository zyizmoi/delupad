//! The pure part of sync: status text, dates and the list of things that need a look.
//! No GPUI and no file system, so it is unit-tested on its own and compiles for the web.

/// Where the built-in sync is, as the status line tells it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Status {
    /// The switch is off.
    #[default]
    Off,
    /// On, but there is no remote address yet.
    NeedsRemote,
    /// Edits are waiting for the two calm minutes to pass.
    Waiting,
    /// A sync is running.
    Syncing,
    /// The last sync worked, at this time (Unix seconds).
    Synced(u64),
    /// The last sync failed; the sentence is for the person (no git words).
    Failed(String),
}

/// "just now", "3 min ago", "2 h ago", "yesterday": the app's one ladder (`ui::when_at`), so the
/// sync line reads like every other time on screen. A time ahead of the clock reads "just now".
pub(crate) fn ago_secs(now: u64, then: u64) -> String {
    if then >= now {
        return "just now".into();
    }
    crate::ui::when_at(now, then)
}

impl Status {
    /// The status bar's words, after "Sync".
    #[cfg_attr(
        not(any(test, target_family = "wasm")),
        expect(
            dead_code,
            reason = "web-only: the browser's sync top bar renders this line"
        )
    )]
    pub(crate) fn line(
        &self,
        now: u64,
        last_sync: u64,
        needs_look: usize,
        not_utf8: usize,
        shared_elsewhere: bool,
    ) -> String {
        let base = match self {
            Self::Off => return String::new(),
            Self::NeedsRemote => "needs an address".to_owned(),
            Self::Waiting => "changes waiting".to_owned(),
            Self::Syncing => "syncing\u{2026}".to_owned(),
            Self::Synced(at) => format!("synced {}", ago_secs(now, *at)),
            Self::Failed(why) => return why.clone(),
        };
        let last = (last_sync > 0 && !matches!(self, Self::Synced(_) | Self::Syncing))
            .then(|| format!(" \u{b7} last synced {}", ago_secs(now, last_sync)));
        let look = (needs_look > 0).then(|| {
            format!(
                " \u{b7} {needs_look} {} to look at",
                if needs_look == 1 { "note" } else { "notes" }
            )
        });
        // Files the library could not read: a fact about the library, not the sync's failure.
        let refused = (not_utf8 > 0).then(|| format!(" \u{b7} {not_utf8} not UTF-8"));
        let shared = shared_elsewhere.then_some(" \u{b7} folder also synced elsewhere");
        format!(
            "{base}{}{}{}{}",
            last.unwrap_or_default(),
            look.unwrap_or_default(),
            refused.unwrap_or_default(),
            shared.unwrap_or_default()
        )
    }
}

/// `YYYY-MM-DD` for a Unix time in seconds (UTC), without a calendar crate.
pub(crate) fn civil_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// What kind of thing needs a look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ItemKind {
    /// A note holding a `> [!conflict]` callout: both versions are in it.
    Callouts,
    /// The other device's whole version, kept beside the original.
    Copy {
        /// The copy's path in the library.
        copy: String,
    },
    /// A conflict copy beside a file that is not UTF-8: both actions a copy offers would
    /// write over the original, so only the explanation is shown.
    NotUtf8 {
        /// The copy's path in the library.
        copy: String,
    },
    /// One device deleted the note, the other edited it: the edit was kept. Nothing to choose.
    Kept,
}

/// A note (or file) that needs a look, for the status line and the Review entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    /// The file, relative to the library.
    pub(crate) path: String,
    /// What is wrong with it.
    pub(crate) kind: ItemKind,
}

/// The report's conflicts that have no file of their own to find again (the rest come from
/// the scan of the library, so they survive a restart).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn notices_from(report: &delu_git::SyncReport) -> Vec<Item> {
    report
        .conflicts
        .iter()
        .filter(|c| c.kind == delu_git::ConflictKind::EditedAndDeleted)
        .map(|c| Item {
            path: c.path.clone(),
            kind: ItemKind::Kept,
        })
        .collect()
}

/// Scan hits plus report notices, minus dismissed paths.
pub(crate) fn visible_items(
    items: &[Item],
    notices: &[Item],
    ignored: &std::collections::HashSet<String>,
) -> Vec<Item> {
    items
        .iter()
        .chain(notices)
        .filter(|i| !ignored.contains(&i.path))
        .cloned()
        .collect()
}

/// The status line's sentence for one sync round's outcomes, as facts (§7):
/// clash merges, binary files kept both ways, and edits that beat deletes.
/// Empty when the round has nothing to tell.
pub(crate) fn outcome_sentence(
    clashes: usize,
    binary_copies: usize,
    kept_after_delete: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if clashes == 1 {
        parts.push("Merged a note changed on two devices. Both versions kept.".to_owned());
    } else if clashes > 1 {
        parts.push(format!(
            "Merged {clashes} notes changed on two devices. Both versions kept."
        ));
    }
    if binary_copies == 1 {
        parts.push("Kept both versions of a file; the other copy is beside it.".to_owned());
    } else if binary_copies > 1 {
        parts.push(format!(
            "Kept both versions of {binary_copies} files; the other copies are beside them."
        ));
    }
    if kept_after_delete == 1 {
        parts.push("Kept a note edited on the other device and deleted here.".to_owned());
    } else if kept_after_delete > 1 {
        parts.push(format!(
            "Kept {kept_after_delete} notes edited on the other device and deleted here."
        ));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil_utc() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(1_796_342_400), "2026-12-04");
        assert_eq!(civil_date(1_709_164_800), "2024-02-29");
        assert_eq!(civil_date(-1), "1969-12-31");
    }

    #[test]
    fn the_status_line_reads_plainly() {
        assert_eq!(Status::Off.line(100, 0, 0, 0, false), "");
        assert_eq!(Status::Syncing.line(100, 0, 0, 0, false), "syncing\u{2026}");
        assert_eq!(
            Status::Synced(40).line(220, 40, 0, 0, false),
            "synced 3 min ago"
        );
        assert_eq!(
            Status::Waiting.line(1000, 700, 0, 0, false),
            "changes waiting \u{b7} last synced 5 min ago"
        );
        assert_eq!(
            Status::Synced(100).line(100, 100, 2, 0, false),
            "synced just now \u{b7} 2 notes to look at"
        );
        assert_eq!(
            Status::Failed("Could not reach the sync server.".into()).line(1, 1, 3, 2, false),
            "Could not reach the sync server."
        );
        assert_eq!(
            Status::NeedsRemote.line(1, 0, 1, 0, false),
            "needs an address \u{b7} 1 note to look at"
        );
    }

    /// Files the library could not read are counted after the sync's own facts, as a fact
    /// about the library: one uses the singular noun unchanged, and a failed sync has
    /// nothing to report (§5).
    #[test]
    fn the_status_line_counts_refused_files() {
        assert_eq!(
            Status::Synced(40).line(220, 40, 0, 2, false),
            "synced 3 min ago \u{b7} 2 not UTF-8"
        );
        assert_eq!(
            Status::Synced(40).line(220, 40, 1, 2, false),
            "synced 3 min ago \u{b7} 1 note to look at \u{b7} 2 not UTF-8"
        );
        assert_eq!(
            Status::Synced(40).line(220, 40, 0, 1, false),
            "synced 3 min ago \u{b7} 1 not UTF-8"
        );
        assert_eq!(
            Status::Failed("Offline.".into()).line(1, 1, 1, 2, false),
            "Offline."
        );
    }

    #[test]
    fn the_status_line_names_a_shared_folder() {
        assert_eq!(
            Status::Synced(40).line(220, 40, 0, 0, true),
            "synced 3 min ago \u{b7} folder also synced elsewhere"
        );
        assert_eq!(Status::Off.line(100, 0, 0, 0, true), "");
    }

    #[test]
    fn the_outcome_sentence_tells_each_fact_once() {
        assert_eq!(outcome_sentence(0, 0, 0), "");
        assert_eq!(
            outcome_sentence(1, 0, 0),
            "Merged a note changed on two devices. Both versions kept."
        );
        assert_eq!(
            outcome_sentence(0, 1, 0),
            "Kept both versions of a file; the other copy is beside it."
        );
        assert_eq!(
            outcome_sentence(0, 0, 1),
            "Kept a note edited on the other device and deleted here."
        );
        assert_eq!(
            outcome_sentence(2, 0, 1),
            "Merged 2 notes changed on two devices. Both versions kept. \
             Kept a note edited on the other device and deleted here."
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn only_edited_and_deleted_become_notices() {
        use delu_git::{ConflictKind, ConflictNotice, SyncReport};
        let report = SyncReport {
            conflicts: vec![
                ConflictNotice {
                    path: "a.md".into(),
                    kind: ConflictKind::SameTextEdited,
                    copy: Some("a (conflict).md".into()),
                },
                ConflictNotice {
                    path: "b.md".into(),
                    kind: ConflictKind::EditedAndDeleted,
                    copy: None,
                },
            ],
            ..SyncReport::default()
        };
        assert_eq!(
            notices_from(&report),
            vec![Item {
                path: "b.md".into(),
                kind: ItemKind::Kept
            }]
        );
    }
}
