//! A server put back from a backup, where one device has sent again what the
//! server lost: another device that had read it too merges from it, not from
//! the backup's older version.

use super::*;

const NOTE: &str = "shared.md";
const BEFORE: &str = "# Plan\n\nfirst\n";
const LOST: &str = "# Plan\n\nfirst\n\nsecond\n";

/// Device 0 wrote [`LOST`] over [`BEFORE`] after the backup and device 1 read
/// it. The server went back, and device 0 has sent it again.
fn sent_again() -> World {
    let mut w = World::new(3);
    w.write(0, NOTE, BEFORE);
    for device in 0..3 {
        w.round(device).expect("before");
    }
    let backup = w.h.backup();
    w.write(0, NOTE, LOST);
    w.round(0).expect("sent");
    w.round(1).expect("read");
    w.h.restore(&backup);
    press(&mut w, 0);
    assert_eq!(w.read(1, NOTE), LOST);
    w
}

/// Sees the message, presses **Merge and sync**, and lets the round run.
fn press(w: &mut World, device: usize) {
    assert!(matches!(w.round(device), Err(EngineError::Rollback)));
    w.merge(device).expect("merge");
    w.round(device).expect("round");
}

/// Device 2 makes `theirs` of the note sent again, device 1 has `ours`, and
/// every device ends with `merged` and no other file.
fn merges(ours: &str, theirs: &str, merged: &str) {
    let mut w = sent_again();
    w.round(2).expect("read");
    w.write(2, NOTE, theirs);
    w.round(2).expect("sent");
    w.write(1, NOTE, ours);
    press(&mut w, 1);
    w.settle(&[0, 1, 2]).expect("settled");
    for device in 0..3 {
        assert_eq!(w.library(device), files(&[(NOTE, merged)]), "{device}");
    }
}

#[test]
fn a_line_reworded_in_a_note_sent_again_is_no_clash() {
    let reworded = LOST.replace("second", "in other words, a second");
    merges(LOST, &reworded, &reworded);
}

#[test]
fn a_line_cut_from_a_note_sent_again_stays_cut() {
    merges(LOST, BEFORE, BEFORE);
}

#[test]
fn a_note_sent_again_and_changed_on_both_sides_has_each_change_once() {
    merges(
        "# Plan\n\nmine\n\nfirst\n\nsecond\n",
        "# Plan\n\nfirst\n\nin other words, a second\n",
        "# Plan\n\nmine\n\nfirst\n\nin other words, a second\n",
    );
}

/// The steps the random test found: the other version is a pair that holds
/// the lost line already.
#[test]
fn a_line_sent_again_inside_a_pair_stands_there_once() {
    let mut w = World::new(3);
    w.write(0, NOTE, "\nfirst\n");
    w.round(0).expect("sent");
    let backup = w.h.backup();
    w.write(1, NOTE, "\nphone\n");
    w.write(0, NOTE, "\nfirst\n\nsecond\n");
    w.round(0).expect("sent");
    let new = w.add(0);
    w.round(new).expect("read");
    w.h.restore(&backup);
    w.settle(&[0, 1, 2, new]).expect("settled");
    for device in 0..=new {
        let text = w.read(device, NOTE);
        assert_eq!(doubled(&text), None, "{device}: {text}");
        assert_eq!(text, w.read(0, NOTE), "{device}");
    }
}

/// What the device last synced is an older version put back on purpose. The
/// server has that one too, but from before the newer one it still shows.
#[test]
fn a_note_put_back_to_an_older_version_is_not_undone() {
    let mut w = World::new(2);
    for text in [BEFORE, LOST] {
        w.write(0, NOTE, text);
        w.round(0).expect("sent");
        w.round(1).expect("read");
    }
    let backup = w.h.backup();
    w.write(0, NOTE, BEFORE);
    w.round(0).expect("put back");
    w.h.restore(&backup);
    press(&mut w, 0);
    w.round(1).expect("read");
    for device in 0..2 {
        assert_eq!(w.read(device, NOTE), BEFORE, "{device}");
    }
}

/// The same after so many changes that this device trimmed its copies of the
/// lost history: with no state both have held, both versions are kept.
#[test]
fn with_no_shared_state_an_older_version_put_back_is_kept_too() {
    let (older, newer) = ("written first\n", "changed later\n");
    let mut w = World::new(2);
    for text in [older, newer] {
        w.write(0, NOTE, text);
        w.round(0).expect("sent");
        w.round(1).expect("read");
    }
    let backup = w.h.backup();
    w.write(0, NOTE, older);
    w.round(0).expect("put back");
    for n in 0..105 {
        w.write(0, "other.md", &format!("edit {n}\n"));
        w.round(0).expect("sent");
    }
    w.h.restore(&backup);
    press(&mut w, 0);
    let text = w.read(0, NOTE);
    assert!(
        text.contains("written first") && text.contains("changed later"),
        "{text}"
    );
}

/// Adds a line at the end of the note, as a person types.
fn add_line(w: &World, device: usize, line: &str) {
    let text = format!("{}\n{line}\n", w.read(device, NOTE));
    w.write(device, NOTE, &text);
}

/// Every device ends with the same note, and each of `lines` once in what a
/// person reads of it: a pair's versions are read one at a time.
fn ends_with_each_once(w: &mut World, lines: &[&str]) {
    let all: Vec<usize> = (0..w.devices.len()).collect();
    w.settle(&all).expect("settled");
    for device in all {
        let text = w.read(device, NOTE);
        assert_eq!(doubled(&text), None, "{device}: {text}");
        assert_eq!(text, w.read(0, NOTE), "{device}");
        for line in lines {
            assert!(text.contains(line), "{device} lost {line}: {text}");
        }
    }
}

/// A round that is cut takes the other device's line and sends nothing, so
/// what this device sends later does not name what it was made from.
#[test]
fn a_line_taken_in_a_cut_round_stands_once() {
    let mut w = World::new(3);
    add_line(&w, 2, "one");
    add_line(&w, 0, "two");
    for line in [None, Some("three")] {
        if let Some(line) = line {
            add_line(&w, 0, line);
        }
        w.round(0).expect("sent");
        w.h.arm_manifest_failure();
        let _ = w.round(2);
        w.h.disarm_manifest_failure();
    }
    add_line(&w, 1, "four");
    ends_with_each_once(&mut w, &["one", "two", "three", "four"]);
}

/// A restore after which two devices each merge what is left, and then each
/// other's: the pairs they wrote meet.
#[test]
fn two_pairs_made_after_a_restore_say_each_line_once() {
    let mut w = World::new(3);
    add_line(&w, 0, "one");
    add_line(&w, 0, "two");
    w.round(0).expect("sent");
    add_line(&w, 1, "three");
    let backup = w.h.backup();
    w.round(1).expect("sent");
    add_line(&w, 0, "four");
    w.round(0).expect("sent");
    let new = w.add(0);
    w.round(new).expect("read");
    add_line(&w, 2, "five");
    w.h.restore(&backup);
    w.round(2).expect("sent");
    ends_with_each_once(&mut w, &["one", "two", "three", "four", "five"]);
}

/// The one double a restore may leave: the device that was added had synced the
/// lost line, then typed one of its own. No line is lost, and no other line
/// stands twice.
#[test]
fn a_line_typed_on_lost_text_may_leave_that_text_twice() {
    let mut w = World::new(3);
    add_line(&w, 1, "one");
    w.round(1).expect("sent");
    w.round(0).expect("read");
    add_line(&w, 1, "two");
    let backup = w.h.backup();
    w.round(2).expect("read");
    add_line(&w, 0, "lost");
    w.round(0).expect("sent");
    let new = w.add(0);
    w.round(new).expect("read");
    add_line(&w, new, "typed on it");
    add_line(&w, 2, "four");
    w.h.restore(&backup);
    w.round(1).expect("sent");
    let all = [0, 1, 2, new];
    w.settle(&all).expect("settled");
    let text = w.read(0, NOTE);
    for line in ["one", "two", "lost", "typed on it", "four"] {
        assert!(text.contains(line), "lost {line}: {text}");
    }
    assert!(matches!(doubled(&text), None | Some("lost")), "{text}");
    let rest: Vec<&str> = text.lines().filter(|line| *line != "lost").collect();
    assert_eq!(doubled(&rest.join("\n")), None, "{text}");
    for device in all {
        assert_eq!(w.read(device, NOTE), text, "{device}");
    }
}

/// The device that was added holds a line the backup does not, and gets it
/// again between two others that were added there.
#[test]
fn a_line_that_comes_back_between_two_others_stands_once() {
    let mut w = World::new(3);
    add_line(&w, 1, "one");
    w.round(1).expect("sent");
    w.round(0).expect("read");
    add_line(&w, 1, "two");
    let backup = w.h.backup();
    w.round(2).expect("read");
    add_line(&w, 0, "three");
    w.round(0).expect("sent");
    let new = w.add(0);
    w.round(new).expect("read");
    add_line(&w, 2, "four");
    w.h.restore(&backup);
    w.round(1).expect("sent");
    ends_with_each_once(&mut w, &["one", "two", "three", "four"]);
}

/// Device 2's merge of "one" with device 0's "two" is about to be sent.
fn about_to_merge() -> World {
    let mut w = World::new(3);
    add_line(&w, 2, "one");
    add_line(&w, 0, "two");
    w.round(0).expect("sent");
    w
}

/// Device 2's round, whose first manifest the server refuses and does not
/// store.
fn refused_round(w: &mut World) -> Result<(), EngineError> {
    w.h.arm_manifest_failure();
    let result = w.round(2);
    w.h.disarm_manifest_failure();
    result
}

/// Device 2's merge is refused twice. The second round takes in "four" from
/// device 0 all the same, and the waiting merge was made without it.
fn a_merge_waits_behind_a_newer_line() -> World {
    let mut w = about_to_merge();
    assert!(refused_round(&mut w).is_err());
    add_line(&w, 2, "three");
    add_line(&w, 0, "four");
    w.round(0).expect("sent");
    refused_round(&mut w).expect("a refused resend still pulls");
    assert!(w.read(2, NOTE).contains("four"));
    add_line(&w, 0, "five");
    w
}

/// Every device has each of `lines`, and exactly once when `once`. None was
/// taken for a stranger: every device is still listed and no change is left
/// out.
fn all_there(w: &World, lines: &[&str], once: bool) {
    for d in 0..w.devices.len() {
        let text = w.read(d, NOTE);
        for line in lines {
            let n = text.lines().filter(|l| l == line).count();
            assert!(
                n == 1 || (n > 1 && !once),
                "{d}: {line} is there {n} times: {text}"
            );
        }
        let state = w.saved_state(d);
        assert_eq!(state["roster"].as_array().map(Vec::len), Some(3), "{d}");
        assert_eq!(state["skipped"].as_array().map_or(0, Vec::len), 0, "{d}");
    }
}

/// Sent later as it is, the waiting merge would put the base back to before the
/// newer line, and the line would come in a second time.
#[test]
fn a_line_taken_in_while_a_merge_waits_stands_once() {
    let mut w = a_merge_waits_behind_a_newer_line();
    w.settle(&[0, 1, 2]).expect("settled");
    all_there(&w, &["one", "two", "three", "four", "five"], true);
}

/// The server stored the merge and the device did not hear so. The same one is
/// sent again, and no second one is made for it.
fn stored_unheard(fault: impl Fn(&mut FakeServer)) {
    let mut w = about_to_merge();
    fault(&mut w.h.server.lock().unwrap());
    assert!(w.round(2).is_err());
    let rows = w.rows_after(0);
    w.round(2).expect("sent again");
    assert_eq!(w.rows_after(0), rows, "nothing new for the same merge");
    add_line(&w, 2, "three");
    add_line(&w, 0, "four");
    w.settle(&[0, 2, 1]).expect("settled");
    all_there(&w, &["one", "two", "three", "four"], true);
}

#[test]
fn a_merge_whose_reply_was_lost_is_not_made_again() {
    stored_unheard(|server| server.lose_manifest_reply = true);
}

#[test]
fn a_merge_stored_before_a_server_error_is_not_made_again() {
    stored_unheard(|server| server.fail_stored_manifest = true);
}

/// The device cannot read whether the server has the waiting merge: the same
/// one goes out again, as it was.
#[test]
fn a_waiting_merge_is_sent_as_it_was_when_the_feed_cannot_be_read() {
    let mut w = a_merge_waits_behind_a_newer_line();
    let before = w.rows_after(0).len();
    w.h.server.lock().unwrap().fail_feed_read = true;
    w.round(2).expect("sent again");
    assert!(
        !w.h.server.lock().unwrap().fail_feed_read,
        "the feed was asked"
    );
    // Its parent is what the device had read before "four": a side branch.
    let first = w.rows_after(0)[before].1;
    let state = w.saved_state(2);
    assert!(
        state["manifest_ids"]
            .as_array()
            .expect("ids")
            .iter()
            .any(|id| *id == first.to_string().as_str()),
        "{state}"
    );
    w.settle(&[0, 1, 2]).expect("settled");
    all_there(&w, &["one", "two", "three", "four", "five"], false);
}

/// A dishonest server stores the merge, says it did not and hides it, so the
/// device makes another. Shown later, the first one is a change like any other.
#[test]
fn a_merge_the_server_hid_and_shows_later_loses_nothing() {
    let mut w = about_to_merge();
    w.h.server.lock().unwrap().fail_stored_manifest = true;
    assert!(w.round(2).is_err());
    let hidden = w.rows_after(0).last().expect("stored").1;
    w.h.server.lock().unwrap().hidden_rows.push(hidden);
    add_line(&w, 2, "three");
    add_line(&w, 0, "four");
    w.round(0).expect("sent");
    refused_round(&mut w).expect("a refused resend still pulls");
    w.round(2).expect("another one is made");
    let last = w.rows_after(0).last().expect("stored").1;
    assert_ne!(last, hidden);
    w.round(0).expect("read");
    add_line(&w, 0, "five");
    w.h.server.lock().unwrap().hidden_rows.clear();
    w.settle(&[0, 1, 2]).expect("settled");
    all_there(&w, &["one", "two", "three", "four", "five"], false);
}

/// A deleted note is only missing from the folder. When the merge that said so
/// is dropped, the next one says it: the note goes on every device, and comes
/// back on none.
#[test]
fn a_delete_in_a_dropped_merge_is_sent_again() {
    const GONE: &str = "gone.md";
    let mut w = World::new(3);
    w.write(0, NOTE, "one\n\ntwo\n");
    w.write(0, GONE, "to be deleted\n");
    for d in 0..3 {
        w.round(d).expect("before");
    }
    super::super::remove(&w.devices[2].vault, GONE);
    w.write(2, NOTE, "two\n");
    assert!(refused_round(&mut w).is_err());
    add_line(&w, 0, "three");
    w.round(0).expect("sent");
    refused_round(&mut w).expect("a refused resend still pulls");
    assert_eq!(w.read(2, NOTE), "two\n\nthree\n", "taken in");
    let there = |w: &World, d: usize| w.library(d).iter().any(|(path, _)| path == GONE);
    assert!(!there(&w, 2), "still deleted here");

    // One manifest says it all. The old one sent late would need a second to
    // join it with device 0's change.
    let manifests = |w: &World| {
        let server = w.h.server.lock().unwrap();
        let (rows, _) = server.store.changes(&w.vault_id, 0, 10_000);
        rows.iter().filter(|row| row.kind != 1).count()
    };
    let before = manifests(&w);
    w.round(2).expect("a new one is made");
    assert_eq!(manifests(&w), before + 1);
    w.round(0).expect("read");
    assert!(!there(&w, 0), "the delete arrived");
    w.settle(&[0, 1, 2]).expect("settled");
    for d in 0..3 {
        assert!(!there(&w, d), "{d}: the deleted note is back");
        assert_eq!(
            w.read(d, NOTE),
            "two\n\nthree\n",
            "{d}: the cut line is back"
        );
    }
}
