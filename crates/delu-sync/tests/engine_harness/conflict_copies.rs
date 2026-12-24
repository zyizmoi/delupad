//! Merging two histories makes conflict copies too, and nothing may be written
//! over by one or lost on the way to it (§3).

use super::*;

const NOTE: &str = "shared.md";
/// Not text, so it never merges.
const PICTURE: &str = "shared.png";
const DEVICES: usize = 5;

/// Adds `line` to the end of `path` on one device.
fn add_line(w: &World, device: usize, path: &str, line: &str) {
    let vault = &w.devices[device].vault;
    let mut bytes = read(vault, path).unwrap_or_else(|| match path {
        PICTURE => vec![0xff, 0xfe],
        _ => Vec::new(),
    });
    bytes.extend(format!("\n{line}\n").bytes());
    seed(vault, path, &bytes);
}

/// A round whose `nth` manifest never lands.
fn cut_round(w: &mut World, device: usize, nth: usize) {
    w.h.refuse_nth_manifest(nth);
    let _ = w.round(device);
    w.h.disarm_manifest_failure();
}

/// A round that ends when the reply to its first manifest is lost: the server
/// has the change, and the device has read nothing of the others.
fn unheard_round(w: &mut World, device: usize) {
    w.h.server.lock().unwrap().lose_manifest_reply = true;
    let _ = w.round(device);
    w.h.server.lock().unwrap().lose_manifest_reply = false;
}

fn all_files(w: &World, device: usize) -> Vec<(String, String)> {
    let vault = &w.devices[device].vault;
    files_in(vault)
        .into_iter()
        .map(|path| {
            let bytes = read(vault, &path).unwrap_or_default();
            (path, String::from_utf8_lossy(&bytes).into_owned())
        })
        .collect()
}

/// Syncs every device until nothing is left to send, then says what is wrong:
/// a round that failed, devices that differ, or a line that is on none.
fn after_syncing(w: &mut World, lines: &[String]) -> Result<(), String> {
    for _ in 0..4 {
        for device in 0..w.devices.len() {
            w.round(device)
                .map_err(|error| format!("device {device}: {error:?}"))?;
        }
    }
    let files = all_files(w, 0);
    for device in 1..w.devices.len() {
        let there = all_files(w, device);
        if there != files {
            return Err(format!("device {device} differs: {there:#?} {files:#?}"));
        }
    }
    let lost: Vec<&String> = lines
        .iter()
        .filter(|line| !files.iter().any(|(_, text)| text.contains(line.as_str())))
        .collect();
    if lost.is_empty() {
        Ok(())
    } else {
        Err(format!("lost {lost:?}: {files:#?}"))
    }
}

/// The sequence a random run found. A device's change is cut short, the others
/// change the same file and one of them makes a copy, then the first change
/// lands beside theirs: the copy that merge makes needs a name of its own.
fn a_late_change_beside_a_copy(path: &str) {
    let mut w = World::new(DEVICES);
    add_line(&w, 4, path, "from the late device");
    cut_round(&mut w, 4, 1);
    let mut lines = vec!["from the late device".to_string()];
    for device in 0..3 {
        lines.push(format!("from device {device}"));
        add_line(&w, device, path, &lines[device + 1]);
    }
    assert_eq!(after_syncing(&mut w, &lines), Ok(()));
}

#[test]
fn a_copy_from_merging_histories_never_takes_the_name_of_another_note() {
    a_late_change_beside_a_copy(NOTE);
}

#[test]
fn a_copy_from_merging_histories_never_takes_the_name_of_another_file() {
    a_late_change_beside_a_copy(PICTURE);
}

/// Every device's change is cut short, then lands with its reply lost: as many
/// histories as devices, and no device has merged any two of them.
#[test]
fn many_histories_merged_at_once_lose_nothing() {
    for path in [NOTE, PICTURE] {
        for count in 2..=DEVICES {
            let mut w = World::new(count);
            let lines: Vec<String> = (0..count).map(|d| format!("from device {d}")).collect();
            for (device, line) in lines.iter().enumerate() {
                add_line(&w, device, path, line);
                cut_round(&mut w, device, 1);
            }
            for device in 0..count {
                unheard_round(&mut w, device);
            }
            assert_eq!(after_syncing(&mut w, &lines), Ok(()), "{count} on {path}");
        }
    }
}

/// Three histories at once, where one note already holds what the other two
/// merge to and a line more: taking it whole takes that line too.
#[test]
fn a_note_that_holds_the_merge_of_the_others_is_taken_whole() {
    let lines = ["one", "two", "more"].map(String::from);
    // Which history is merged last hangs on ids, so each device has each part.
    for full in 0..3 {
        for (first, second) in [("one", "two"), ("two", "one")] {
            let mut w = World::new(3);
            let mut others = ["one", "two"].into_iter();
            for device in 0..3 {
                let text = if device == full {
                    format!(
                        "{CLASH_OPEN}\n{first}\n{CLASH_ALSO}\n{second}\n{CLASH_CLOSE}\n\nmore\n"
                    )
                } else {
                    format!("{}\n", others.next().unwrap())
                };
                w.write(device, NOTE, &text);
                cut_round(&mut w, device, 1);
            }
            for device in 0..3 {
                unheard_round(&mut w, device);
            }
            assert_eq!(after_syncing(&mut w, &lines), Ok(()), "{full} {first}");
        }
    }
}

#[derive(Debug, Clone)]
enum Turn {
    Write { device: usize, path: &'static str },
    Round(usize),
    Cut { device: usize, nth: usize },
    Unheard(usize),
}

fn turn() -> impl Strategy<Value = Turn> {
    let device = || 0..DEVICES;
    prop_oneof![
        4 => (device(), prop_oneof![3 => Just(NOTE), 1 => Just(PICTURE)])
            .prop_map(|(device, path)| Turn::Write { device, path }),
        2 => device().prop_map(Turn::Round),
        4 => (device(), 1usize..=2).prop_map(|(device, nth)| Turn::Cut { device, nth }),
        3 => device().prop_map(Turn::Unheard),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Rounds cut at either manifest, and replies that are lost, leave many histories to merge: every line
    /// any device wrote ends up on all of them.
    #[test]
    fn cut_rounds_lose_nothing(turns in prop::collection::vec(turn(), 1..20)) {
        let mut w = World::new(DEVICES);
        let mut lines = Vec::new();
        for (n, turn) in turns.into_iter().enumerate() {
            match turn {
                Turn::Write { device, path } => {
                    // One word, which no merge can split.
                    let line = format!("entry{n}from{device}");
                    add_line(&w, device, path, &line);
                    lines.push(line);
                }
                Turn::Round(device) => {
                    let _ = w.round(device);
                }
                Turn::Cut { device, nth } => cut_round(&mut w, device, nth),
                Turn::Unheard(device) => unheard_round(&mut w, device),
            }
        }
        let result = after_syncing(&mut w, &lines);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }
}
