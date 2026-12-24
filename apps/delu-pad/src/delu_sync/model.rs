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

/// Under "Syncing stopped" when the server went back in time, before the
/// press that carries on from it.
pub(crate) const MERGE_EXPLAINED: &str = "Nothing gets deleted. Notes changed in two places keep both versions, and deleted notes may come back. If you did not restore the server, check it first.";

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

/// What that screen says about removed devices: a restore from before the
/// removal lets them back in. `back` holds the names of those the server
/// lists again, which Merge and sync removes.
pub(crate) fn removed_back_sentence(back: &[&str]) -> String {
    match back.len() {
        0 => "A device you removed may be back.".to_owned(),
        1 => format!(
            "{} was removed, but this older server let it back in. Merge and sync removes it again.",
            name_list(back)
        ),
        _ => format!(
            "{} were removed, but this older server let them back in. Merge and sync removes them again.",
            name_list(back)
        ),
    }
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
pub(crate) fn remove_sentence(name: &str) -> String {
    format!(
        "{name} can no longer sync, and cannot read anything you save from now on. It keeps what it already has."
    )
}

/// The Remove sheet's smaller last line: the app cannot know where the
/// recovery key was saved.
pub(crate) const RECOVERY_KEY_THERE: &str = "If your recovery key is saved on that device, delete the synced copy and turn sync on again to get a new one.";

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
const BOTH_KEPT: &str = "and keeps both versions where it cannot choose for you.";

/// What the consent sheet says about the notes a joining device shares with the synced copy,
/// before its first sync. None when there are none.
pub(crate) fn join_preview_sentence(same: usize, differ: usize) -> Option<String> {
    let head = match same + differ {
        0 => return None,
        1 => "1 note here is also in the synced copy.".to_owned(),
        total => format!("{total} notes here are also in the synced copy."),
    };
    let rest = match (same, differ) {
        (1, 0) => "It is the same and stays as it is.".to_owned(),
        (_, 0) => "They are the same and stay as they are.".to_owned(),
        (0, 1) => format!("It differs. The first sync merges it, {BOTH_KEPT}"),
        (0, _) => format!("They differ. The first sync merges them, {BOTH_KEPT}"),
        _ => {
            let same = match same {
                1 => "1 is the same and stays as it is.".to_owned(),
                n => format!("{n} are the same and stay as they are."),
            };
            let differ = match differ {
                1 => "1 differs. The first sync merges it".to_owned(),
                n => format!("{n} differ. The first sync merges them"),
            };
            format!("{same} {differ}, {BOTH_KEPT}")
        }
    };
    Some(format!("{head} {rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_preview_sentences() {
        assert_eq!(join_preview_sentence(0, 0), None);
        assert_eq!(
            join_preview_sentence(9, 3).unwrap(),
            "12 notes here are also in the synced copy. 9 are the same and stay as they are. \
             3 differ. The first sync merges them, and keeps both versions where it cannot choose \
             for you."
        );
        assert_eq!(
            join_preview_sentence(1, 1).unwrap(),
            "2 notes here are also in the synced copy. 1 is the same and stays as it is. \
             1 differs. The first sync merges it, and keeps both versions where it cannot choose \
             for you."
        );
        assert_eq!(
            join_preview_sentence(0, 1).unwrap(),
            "1 note here is also in the synced copy. It differs. The first sync merges it, and \
             keeps both versions where it cannot choose for you."
        );
        assert_eq!(
            join_preview_sentence(2, 0).unwrap(),
            "2 notes here are also in the synced copy. They are the same and stay as they are."
        );
    }

    #[test]
    fn removed_devices_that_are_back_are_named() {
        assert_eq!(
            removed_back_sentence(&[]),
            "A device you removed may be back."
        );
        assert_eq!(
            removed_back_sentence(&["Pixel"]),
            "Pixel was removed, but this older server let it back in. Merge and sync removes it again."
        );
        assert_eq!(
            removed_back_sentence(&["Pixel", "", "Studio"]),
            "Pixel, A device and Studio were removed, but this older server let them back in. Merge and sync removes them again."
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
    fn dates_are_civil_utc() {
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
