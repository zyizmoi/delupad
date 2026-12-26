//! The pure part of sync: status text, dates and the list of things that need a look.
//! No GPUI and no file system, so it is unit-tested on its own and compiles for the web.

use delu_sync::engine::{SkipReason, SkipRecord};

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
    /// The last sync worked, at this time (Unix seconds), but for this many files.
    Synced(u64, usize),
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

/// "Synced 3 min ago", and how many files did not make it.
pub(crate) fn synced_words(ago: &str, except: usize) -> String {
    match except {
        0 => format!("Synced {ago}"),
        1 => format!("Synced {ago}, except 1 file"),
        n => format!("Synced {ago}, except {n} files"),
    }
}

/// What the Sync page says about a file the last round skipped. `None`: said elsewhere (an
/// unknown version is "update Delupad").
pub(crate) fn skip_line(skip: &SkipRecord) -> Option<String> {
    let path = &skip.path;
    Some(match skip.reason {
        SkipReason::NameNotAllowed => {
            format!("Could not save \"{path}\" here. This device does not allow that name.")
        }
        SkipReason::UnwritablePath => format!(
            "Could not save \"{path}\" here. Check that there is free space and that the folder can be changed."
        ),
        SkipReason::HistoryRefused => format!(
            "Could not save \"{path}\" here, because the version before it could not be kept. Check that there is free space."
        ),
        SkipReason::NameTaken => format!(
            "Could not save \"{path}\" here. Another file's name differs only in capitals or accents."
        ),
        SkipReason::ChangedDuringRound => {
            format!("\"{path}\" changed while it was syncing. Delupad tries again soon.")
        }
        SkipReason::BadEntry => format!(
            "\"{path}\" arrived damaged, so your copy was left as it is. Save it again on the device that changed it."
        ),
        _ => return None,
    })
}

/// Whether the next round may get this file through by itself.
pub(crate) fn tried_again(skip: &SkipRecord) -> bool {
    matches!(
        skip.reason,
        SkipReason::ChangedDuringRound | SkipReason::HistoryRefused
    )
}

/// The skips the person is told of: one for each path. A file of the app's own that changed
/// while a round ran is nothing to say.
pub(crate) fn told_skips(skips: &[SkipRecord]) -> Vec<SkipRecord> {
    let mut seen = std::collections::BTreeSet::new();
    skips
        .iter()
        .filter(|skip| {
            !(skip.reason == SkipReason::ChangedDuringRound
                && skip.path.split('/').any(|part| part == ".delu"))
                && skip_line(skip).is_some()
                && seen.insert(skip.path.as_str())
        })
        .cloned()
        .collect()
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
    deleted_elsewhere: usize,
    their_device: &str,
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
    if deleted_elsewhere > 0 {
        let device = if their_device.is_empty() {
            "another device"
        } else {
            their_device
        };
        if deleted_elsewhere == 1 {
            parts.push(format!(
                "Moved a note deleted on {device} to the Trash here."
            ));
        } else {
            parts.push(format!(
                "Moved {deleted_elsewhere} notes deleted on {device} to the Trash here."
            ));
        }
    }
    parts.join(" ")
}

/// The sync card's one line about what a round had to say. Saved until the
/// person closes it; a newer one takes its place.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum CardLine {
    /// Notes may have come back after a device was removed.
    CameBack,
    /// A change could not be read and was left out.
    Unread,
    /// The server does not have the content of some files.
    Missing {
        /// The name of one of them.
        name: String,
        /// How many there are.
        count: usize,
    },
}

impl CardLine {
    /// The line `report` calls for, if any. A round with more than one thing
    /// to say shows the one that asks most of the person.
    pub(crate) fn of(report: &delu_sync::engine::RoundReport) -> Option<Self> {
        if let Some(first) = report.missing.first() {
            Some(Self::Missing {
                name: first.rsplit('/').next().unwrap_or(first).to_owned(),
                count: report.missing.len(),
            })
        } else if report.unread && !report.nothing_read {
            // With nothing arriving, the card's status says that instead.
            Some(Self::Unread)
        } else {
            report.came_back.then_some(Self::CameBack)
        }
    }

    pub(crate) fn sentence(&self) -> String {
        match self {
            Self::CameBack => {
                "Some notes may have come back after a device was removed. Nothing was deleted."
                    .to_owned()
            }
            Self::Unread => {
                "A change from another device could not be read, so it was left out. Your notes are unchanged."
                    .to_owned()
            }
            Self::Missing { name, count: 1 } => format!(
                "\u{201c}{name}\u{201d} is missing on your sync server, so your copy was left as it is. To send it again, save it on the device that changed it."
            ),
            Self::Missing { count, .. } => format!(
                "{count} files are missing on your sync server, so your copies were left as they are. To send them again, save them on the devices that changed them."
            ),
        }
    }
}

/// "A", "A and B", "A, B and C". An unnamed device is "A device".
fn name_list(names: &[&str]) -> String {
    let name = |n: &&str| if n.is_empty() { "A device" } else { n }.to_owned();
    match names.split_last() {
        None => String::new(),
        Some((one, [])) => name(one),
        Some((last, head)) => format!(
            "{} and {}",
            head.iter().map(name).collect::<Vec<_>>().join(", "),
            name(last)
        ),
    }
}

/// What a restored server's row says about removed devices: a restore from before the
/// removal lets them back in. `back` holds the names of those the server lists again, which
/// Merge and sync removes; none are named when there are none.
pub(crate) fn removed_back_sentence(back: &[&str]) -> Option<String> {
    Some(match back.len() {
        0 => return None,
        1 => format!(
            "{} was removed, but this older server let it back in. Merge and sync removes it again.",
            name_list(back)
        ),
        _ => format!(
            "{} were removed, but this older server let them back in. Merge and sync removes them again.",
            name_list(back)
        ),
    })
}

/// What a removal or Merge and sync says when the server signed out devices
/// besides those chosen: `others` of them. None when nobody else went.
pub(crate) fn signed_out_too_sentence(others: usize) -> Option<String> {
    match others {
        0 => None,
        1 => Some("1 other device was signed out too. Add it again if it is yours.".to_owned()),
        _ => Some(format!(
            "{others} other devices were signed out too. Add them again if they are yours."
        )),
    }
}

/// The Remove sheet's first line.
pub(crate) const REMOVE_SENTENCE: &str = "It stops syncing and cannot read anything you save from now on. It keeps the notes it already has.";

/// The Remove sheet's way on when the server will not take the removal.
pub(crate) const REMOVE_FAILS: &str =
    "If removing fails (a full server, say), use your recovery key.";

/// How long a deleted copy stays on the server (`sync-protocol.md` §7.5).
pub(crate) const GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// What a library that was recovered only in part says.
pub(crate) const NEWER_MISSING: &str = "Newer changes may be missing, so nothing is sent from this device. Make a new copy from these notes to send again.";

/// The day a time in Unix milliseconds falls on, `offset` seconds from UTC.
pub(crate) fn day_of(ms: i64, offset: i64) -> String {
    civil_date(ms.div_euclid(1000) + offset)
}

/// Midnight UTC on a clock `offset` seconds from UTC, as `HH:MM`.
pub(crate) fn utc_midnight_at(offset: i64) -> String {
    let secs = offset.rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// Who can take a running delete back.
pub(crate) fn who_can_cancel(by_key: bool) -> &'static str {
    if by_key {
        "Only the recovery key can cancel this."
    } else {
        "Any added device can cancel this."
    }
}

/// Names what a delete is about, so that the wrong library is noticed: the
/// server, and how the Library ID starts.
pub(crate) fn which_library(host: &str, library_id: &str) -> String {
    let start: String = library_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(4)
        .collect();
    format!(
        "{host} \u{b7} Library ID {}\u{2026}",
        start.to_ascii_uppercase()
    )
}

/// What the Use key sheet says once the key has cancelled a delete.
pub(crate) const COPY_KEPT: &str =
    "The synced copy is kept. Choose devices now, or press Done to leave them as they are.";

/// The date and way back, on the sheet that deletes the synced copy from an added device.
pub(crate) fn delete_sentence(host: &str, date: &str) -> String {
    format!(
        "It is gone on {date}. Until then any added device, or your recovery key, can cancel. After that the copy on {host} is gone for good and your recovery key opens nothing."
    )
}

/// The sheet that deletes the synced copy with the recovery key.
pub(crate) fn key_delete_sentence(date: &str) -> String {
    format!(
        "It is gone on {date}. Only your recovery key can cancel this. Your other devices stop syncing, and the notes on your devices stay."
    )
}

/// What the Use key sheet says while the copy is being deleted.
pub(crate) fn opening_keeps_it(date: &str) -> String {
    format!("This synced copy is being deleted, gone on {date}. Opening it with your key keeps it.")
}

/// The sheet that makes a new copy and deletes the old one with its key.
pub(crate) fn key_start_over_sentence(date: Option<&str>) -> String {
    let gone = date.map_or_else(
        || "gone 7 days later".to_owned(),
        |date| format!("gone on {date}"),
    );
    format!(
        "Makes a new synced copy from the notes on this device. The copy your other devices use is {gone}, and they must be added again."
    )
}

/// The one case where removing is not enough, its question and what to do then: the app
/// cannot know where the recovery key was saved.
pub(crate) const RECOVERY_KEY_THERE: [&str; 2] = [
    "Is your recovery key saved on it?",
    "Then removing is not enough. Make a new copy instead.",
];

/// The Remove sheet's line about devices this one cannot give the new key to,
/// which go with the removal. None when there are none.
pub(crate) fn removed_too_sentence(names: &[&str]) -> Option<String> {
    let list = name_list(names);
    match names.len() {
        0 => None,
        1 => Some(format!(
            "{list} will be removed too: your device list does not have it yet, so it cannot get the new key. Nothing on it is deleted, and you can add it again."
        )),
        _ => Some(format!(
            "{list} will be removed too: your device list does not have them yet, so they cannot get the new key. Nothing on them is deleted, and you can add them again."
        )),
    }
}

/// How a merge at join ends. A note changed on one side only takes that change, so it does not
/// promise two versions of every note that differs.
const DIFFERS: &str = "differs: where both changed, both versions stay in the note and you choose";
const DIFFER: &str = "differ: where both changed, both versions stay in the note and you choose";

/// What the last step says about the notes that are only in the synced copy. The count is the
/// one [`shared_notes`] is read with.
pub(crate) fn arriving_notes(only_there: usize) -> Option<String> {
    match only_there {
        0 => None,
        1 => Some("1 note from the synced copy will arrive here.".to_owned()),
        n => Some(format!("{n} notes from the synced copy will arrive here.")),
    }
}

/// What the last step says about the notes a new device shares with the synced
/// copy, before its first sync: the line over the counts, then each count with
/// what happens to those notes. None when there are none.
pub(crate) fn shared_notes(
    same: usize,
    differ: usize,
) -> Option<(String, Vec<(usize, &'static str)>)> {
    let head = match same + differ {
        0 => return None,
        1 => "1 note here is in the synced copy too.".to_owned(),
        total => format!("{total} notes here are in the synced copy too."),
    };
    let counts = [
        (
            same,
            "is the same and stays as it is",
            "are the same and stay as they are",
        ),
        (differ, DIFFERS, DIFFER),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| (n, if n == 1 { one } else { many }))
    .collect();
    Some((head, counts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_notes_are_counted_by_what_happens_to_them() {
        assert_eq!(shared_notes(0, 0), None);
        assert_eq!(
            shared_notes(9, 3),
            Some((
                "12 notes here are in the synced copy too.".to_owned(),
                vec![(9, "are the same and stay as they are"), (3, DIFFER)],
            ))
        );
        assert_eq!(
            shared_notes(0, 1),
            Some((
                "1 note here is in the synced copy too.".to_owned(),
                vec![(1, DIFFERS)],
            ))
        );
        assert_eq!(
            shared_notes(1, 0).map(|(_, counts)| counts),
            Some(vec![(1, "is the same and stays as it is")])
        );
    }

    #[test]
    fn removed_devices_that_are_back_are_named() {
        assert_eq!(removed_back_sentence(&[]), None);
        assert_eq!(
            removed_back_sentence(&["Pixel"]).as_deref(),
            Some(
                "Pixel was removed, but this older server let it back in. Merge and sync removes it again."
            )
        );
        assert_eq!(
            removed_back_sentence(&["Pixel", "", "Studio"]).as_deref(),
            Some(
                "Pixel, A device and Studio were removed, but this older server let them back in. Merge and sync removes them again."
            )
        );
    }

    #[test]
    fn devices_signed_out_besides_the_chosen_one_are_said() {
        assert_eq!(signed_out_too_sentence(0), None);
        assert_eq!(
            signed_out_too_sentence(1).as_deref(),
            Some("1 other device was signed out too. Add it again if it is yours.")
        );
        assert_eq!(
            signed_out_too_sentence(3).as_deref(),
            Some("3 other devices were signed out too. Add them again if they are yours.")
        );
    }

    #[test]
    fn devices_removed_along_are_named() {
        assert_eq!(removed_too_sentence(&[]), None);
        assert_eq!(
            removed_too_sentence(&["Pixel"]).as_deref(),
            Some(
                "Pixel will be removed too: your device list does not have it yet, so it cannot get the new key. Nothing on it is deleted, and you can add it again."
            )
        );
        let two = removed_too_sentence(&["Pixel", "Studio"]).expect("a line");
        assert!(
            two.starts_with("Pixel and Studio will be removed too"),
            "{two}"
        );
    }

    #[test]
    fn the_daily_limit_names_a_local_time() {
        assert_eq!(utc_midnight_at(0), "00:00");
        assert_eq!(utc_midnight_at(8 * 3600), "08:00");
        assert_eq!(utc_midnight_at(-(3 * 3600 + 1800)), "20:30");
    }

    #[test]
    fn every_delete_says_when_and_who() {
        let date = "2026-12-31";
        for said in [
            delete_sentence("sync.example", date),
            key_delete_sentence(date),
        ] {
            assert!(said.contains(date) && said.contains("cancel"), "{said}");
        }
        assert!(key_start_over_sentence(Some(date)).contains(date));
        assert!(key_start_over_sentence(None).contains("7 days"));
        assert!(opening_keeps_it(date).contains(date));
        assert!(who_can_cancel(true).contains("recovery key"));
    }

    #[test]
    fn a_delete_names_the_server_and_the_library() {
        let said = which_library("sync.example", "ab3d-ef9h jk");
        assert_eq!(said, "sync.example \u{b7} Library ID AB3D\u{2026}");
    }

    #[test]
    fn dates_are_civil_utc() {
        assert_eq!(day_of(1_796_342_400_000, 0), "2026-12-04");
        assert_eq!(day_of(1_796_342_400_000, -3600), "2026-12-03");
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(1_796_342_400), "2026-12-04");
        assert_eq!(civil_date(1_709_164_800), "2024-02-29");
        assert_eq!(civil_date(-1), "1969-12-31");
    }

    #[test]
    fn the_outcome_sentence_tells_each_fact_once() {
        assert_eq!(outcome_sentence(0, 0, 0, 0, ""), "");
        assert_eq!(
            outcome_sentence(1, 0, 0, 0, ""),
            "Merged a note changed on two devices. Both versions kept."
        );
        assert_eq!(
            outcome_sentence(0, 1, 0, 0, ""),
            "Kept both versions of a file; the other copy is beside it."
        );
        assert_eq!(
            outcome_sentence(0, 0, 1, 0, ""),
            "Kept a note edited on the other device and deleted here."
        );
        assert_eq!(
            outcome_sentence(2, 0, 1, 0, ""),
            "Merged 2 notes changed on two devices. Both versions kept. \
             Kept a note edited on the other device and deleted here."
        );
        // H3: deletes that arrived from another device, named by device.
        assert_eq!(
            outcome_sentence(0, 0, 0, 1, "Studio Mac"),
            "Moved a note deleted on Studio Mac to the Trash here."
        );
        assert_eq!(
            outcome_sentence(0, 0, 0, 3, ""),
            "Moved 3 notes deleted on another device to the Trash here."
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
