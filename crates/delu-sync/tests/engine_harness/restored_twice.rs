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
    let reworded = LOST.replace("second", "second, in other words");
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
        "# Plan\n\nfirst\n\nsecond, in other words\n",
        "# Plan\n\nmine\n\nfirst\n\nsecond, in other words\n",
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
