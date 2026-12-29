//! The head an adding device signs into its invite is what keeps a new device
//! from being shown an older state (sync-clearing.md §5).

use super::*;

impl World {
    /// Device 0 sends two more changes. Returns the feed's last row from
    /// before them.
    fn two_more(&mut self) -> u64 {
        let seen = self.last_seq();
        for text in ["newer\n", "newest\n"] {
            self.write(0, "a.md", text);
            self.round(0).expect("sent");
        }
        seen
    }

    fn show_only_up_to(&mut self, seen: u64) {
        let hidden = self
            .rows_after(seen)
            .into_iter()
            .map(|(_, id)| id)
            .collect();
        self.h.server.lock().unwrap().hidden_rows = hidden;
    }
}

#[test]
fn a_new_device_is_not_shown_a_state_from_before_it_was_added() {
    for removal in [false, true] {
        let mut w = World::new(3);
        if removal {
            w.remove(0, 2).expect("removed");
            w.round(0).expect("follows");
        }
        let seen = w.two_more();
        let added = w.add(0);
        w.show_only_up_to(seen);
        assert!(
            matches!(w.round(added), Err(EngineError::Rollback)),
            "removal {removal}"
        );
        w.h.server.lock().unwrap().hidden_rows.clear();
        w.round(added).expect("the whole feed");
        assert_eq!(w.library(added), w.library(0), "removal {removal}");
    }
}

#[test]
fn an_approver_that_has_synced_nothing_yet_gives_the_head_it_was_given() {
    let mut w = World::new(2);
    let given = w.head_to_give(0);
    let fresh = w.add(0);
    assert_eq!(w.head_to_give(fresh), given);
    let third = w.add(fresh);
    w.round(third).expect("joins");
    assert_eq!(w.library(third), w.library(0));
}

#[test]
fn a_round_between_invite_and_approval_does_not_stop_it() {
    let mut w = World::new(2);
    let head = w.head_to_give(0);
    w.two_more();
    let added = w.add_given(0, head);
    w.round(added).expect("joins");
    assert_eq!(w.library(added), w.library(0));
}

/// The approver's own saved head can still be of the history before the
/// removal: it removed a device itself, or another did.
#[test]
fn an_approver_just_after_a_removal_adds_a_device() {
    for by in [0, 1] {
        let mut w = World::new(3);
        w.two_more();
        w.remove(by, 2).expect("removed");
        let added = w.add(0);
        w.round(added).expect("joins");
        w.round(0).expect("follows");
        w.round(added).expect("settles");
        assert_eq!(w.library(added), w.library(0), "removed by {by}");
    }
}

/// An app from before this gives the first head it ever had.
#[test]
fn a_device_given_the_first_head_joins_after_a_removal() {
    let mut w = World::new(3);
    let first = w.session(0).head_manifest_id.expect("the first head");
    w.two_more();
    w.remove(0, 2).expect("removed");
    w.round(0).expect("follows");
    let added = w.add_given(0, first);
    w.round(added).expect("joins");
    assert_eq!(w.library(added), w.library(0));
}
