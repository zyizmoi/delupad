//! The tick boxes: nothing beside a note goes without one, and each takes back what it sent.

use delu_annot::{Anchor, Annotation, Author, Event, EventId, Kind, to_jsonl};

use super::super::getting_started::click;
use super::*;

const ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

const MAIN: &str = "---\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\nstatus: PRIVATE-PROPERTY\n---\n\
                    # Parking\n\nCities copy the same parking quota. See [[Sources]].\n";

/// A comments log with one comment of the author's own on `quota`.
fn log(body: &str) -> String {
    let mut anchor = Anchor::from_range("parking quota", 0, 13);
    anchor.exact = "parking quota".to_owned();
    let mut comment = Annotation::new("c1", ID, Kind::Comment, Author::User, anchor, 1);
    comment.body = body.to_owned();
    to_jsonl(&[Event::Created {
        event_id: EventId::new("e1"),
        at: 1,
        annotation: comment,
    }])
    .expect("a log")
}

/// A note with a property, a comment and a link to another note.
fn beside(cx: &mut TestAppContext) -> (Rig, &mut VisualTestContext) {
    let path = format!(".delu/annotations/{ID}.jsonl");
    let comment = log("PRIVATE-COMMENT");
    rig(
        cx,
        &[
            ("Parking", MAIN),
            ("Sources", "PRIVATE-LINKED words.\n"),
            ("Newer", "PRIVATE-NEWER words.\n"),
            (&path, &comment),
        ],
    )
}

fn open_panel(rig: &Rig, cx: &mut VisualTestContext) {
    rig.ws
        .update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
    cx.run_until_parked();
}

/// Presses a box or a button of the open panel and lets what follows land.
fn press(cx: &mut VisualTestContext, name: &'static str) {
    click(cx, name);
    cx.run_until_parked();
}

const BOXES: [&str; 3] = ["share-comments", "share-properties", "share-linked"];

#[gpui::test]
fn nothing_beside_the_note_goes_without_its_tick(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    assert!(shows(&url, "parking quota"));
    assert!(!shows(&url, "PRIVATE"));
    rig.write(cx, "alpha ");
    wait(cx, 40);
    assert!(shows(&url, "alpha") && !shows(&url, "PRIVATE"));
}

#[gpui::test]
fn boxes_ticked_before_make_link_go_with_the_first_send(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    open_panel(&rig, cx);
    for name in BOXES {
        press(cx, name);
    }
    assert_eq!(
        rig.wire.take(),
        Vec::<String>::new(),
        "a tick alone sends nothing"
    );
    rig.ws.update(cx, |w, cx| w.share_make(cx));
    cx.run_until_parked();
    let kept = link(cx).expect("a link");
    let url = cx
        .update(|_, cx| sharing(cx).read(cx).url(&kept.shared.link))
        .expect("its address");
    for words in [
        "PRIVATE-PROPERTY",
        "PRIVATE-COMMENT",
        "PRIVATE-LINKED",
        "about:srcdoc#delu-n1",
    ] {
        assert!(shows(&url, words), "{words}");
    }
    assert!(!shows(&url, "PRIVATE-NEWER"));
    assert!(
        !rig.text("Sources.md").contains("delu-id"),
        "a linked note is not written"
    );
}

#[gpui::test]
fn a_box_ticked_on_a_link_sends_at_once_and_unticked_takes_back(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    open_panel(&rig, cx);
    for (name, words) in
        BOXES
            .into_iter()
            .zip(["PRIVATE-COMMENT", "PRIVATE-PROPERTY", "PRIVATE-LINKED"])
    {
        press(cx, name);
        assert!(shows(&url, words), "{name} sends");
        press(cx, name);
        assert!(!shows(&url, words), "{name} takes back");
    }
}

#[gpui::test]
fn an_untick_the_server_has_not_had_is_said_and_sent_later(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    open_panel(&rig, cx);
    press(cx, "share-comments");
    assert!(cx.debug_bounds("share-still").is_none());
    rig.wire.cut.store(true, Ordering::SeqCst);
    press(cx, "share-comments");
    assert!(shows(&url, "PRIVATE-COMMENT"));
    assert!(cx.debug_bounds("share-still").is_some());
    rig.wire.cut.store(false, Ordering::SeqCst);
    rig.ws.update(cx, |w, cx| w.share_retry(cx));
    cx.run_until_parked();
    assert!(!shows(&url, "PRIVATE-COMMENT"));
    assert!(cx.debug_bounds("share-still").is_none());
}

#[gpui::test]
fn a_note_linked_after_the_tick_waits_to_be_shared(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    open_panel(&rig, cx);
    press(cx, "share-linked");
    let text = rig.text("Parking.md") + "\nAnd [[Newer]].\n";
    std::fs::write(rig.file("Parking.md"), text).expect("linked");
    rig.changed_outside(cx);
    wait(cx, 40);
    open_panel(&rig, cx);
    assert!(shows(&url, "And ") && !shows(&url, "PRIVATE-NEWER"));
    assert!(cx.debug_bounds("share-new").is_some());
    press(cx, "share-new-add");
    assert!(shows(&url, "PRIVATE-NEWER"));
    assert!(cx.debug_bounds("share-new").is_none());
}

#[gpui::test]
fn a_linked_note_or_a_comment_that_changes_goes_again(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    open_panel(&rig, cx);
    press(cx, "share-comments");
    press(cx, "share-linked");
    std::fs::write(rig.file("Sources.md"), "Rewritten in the linked note.\n").expect("written");
    rig.changed_outside(cx);
    assert!(shows(&url, "Rewritten in the linked note."));
    let path = rig.file(&format!(".delu/annotations/{ID}.jsonl"));
    std::fs::write(path, log("A second thought.")).expect("commented");
    rig.changed_outside(cx);
    assert!(shows(&url, "A second thought."));
    // Gone from the library, it leaves the page.
    std::fs::remove_file(rig.file("Sources.md")).expect("removed");
    rig.changed_outside(cx);
    assert!(!shows(&url, "Rewritten in the linked note."));
}

#[gpui::test]
fn a_note_in_a_folder_delu_skips_never_goes(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let main = "# Parking\n\nSee [[day]] and [the day](Journal/day.md).\n";
    let (rig, cx) = rig(
        cx,
        &[
            ("Parking", main),
            ("Journal/day", "PRIVATE-JOURNAL words.\n"),
        ],
    );
    let url = rig.make(cx);
    open_panel(&rig, cx);
    press(cx, "share-linked");
    assert!(!shows(&url, "PRIVATE-JOURNAL"));
    assert!(link(cx).is_some_and(|k| k.extras.linked.is_none()));
}

#[gpui::test]
fn a_box_does_not_agree_to_a_picture_that_broke_in_the_note(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    let url = rig.make(cx);
    let text = rig.text("Parking.md") + "\n![](.assets/gone.png)\n";
    std::fs::write(rig.file("Parking.md"), text).expect("broken");
    rig.changed_outside(cx);
    open_panel(&rig, cx);
    press(cx, "share-comments");
    assert!(
        !shows(&url, "PRIVATE-COMMENT"),
        "the picture holds the send"
    );
    assert!(link(cx).is_some_and(|k| k.agreed_unread.is_empty()));
}

#[gpui::test]
fn every_new_link_starts_with_no_box_ticked(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    rig.make(cx);
    open_panel(&rig, cx);
    press(cx, "share-properties");
    assert!(link(cx).is_some_and(|k| k.extras.properties));
    press(cx, "share-stop");
    rig.make(cx);
    let kept = cx.update(|_, cx| sharing(cx).read(cx).book.live().next().cloned());
    assert!(kept.is_some_and(|k| !k.extras.any() && !k.readers.any()));
}

#[gpui::test]
fn a_box_with_nothing_to_cover_is_still_named(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = rig(cx, &[("Parking", "# Parking\n\nWords.\n")]);
    cx.update(|window, _| window.activate_a11y_for_test());
    open_panel(&rig, cx);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx
        .update(|window, _| window.a11y_tree_for_test())
        .expect("a tree was sent");
    for name in ["Comments", "Properties", "Linked notes"] {
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == gpui::Role::CheckBox && node.label() == Some(name))
            .unwrap_or_else(|| panic!("no box named {name:?}"));
        assert!(node.is_disabled(), "{name}");
    }
}

/// A link this device can no longer change takes no tick and promises nothing.
#[gpui::test]
fn a_link_that_takes_no_change_offers_no_box(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = beside(cx);
    rig.make(cx);
    open_panel(&rig, cx);
    *rig.wire.refuse.lock().expect("lock") = Some((403, "not_your_link"));
    press(cx, "share-comments");
    assert_eq!(link(cx).and_then(|k| k.wait), Some(Wait::NotAllowed));
    for name in BOXES {
        assert!(cx.debug_bounds(name).is_none(), "{name}");
    }
}

/// A linked note goes with the page from the shared note's own folder, though the other folder's
/// note of that name was opened since.
#[gpui::test]
fn a_linked_note_is_never_its_namesake(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[super::PASSWORD]);
    let (rig, cx) = rig(
        cx,
        &[
            ("Parking", "See [[Sources]].\n"),
            ("Sources", "Our own words.\n"),
        ],
    );
    let dir = delu_doc::test_dir::test_dir("delu-share-second").join("second");
    std::fs::create_dir_all(&dir).expect("temp library");
    std::fs::write(dir.join("Sources.md"), "PRIVATE words.\n").expect("note");
    rig.ws.update(cx, |w, _| {
        w.store.add_folder(&dir).expect("added");
    });
    rig.changed_outside(cx);
    let (shared, namesake) = rig.ws.read_with(cx, |w, _| {
        let row = |name: &str, second: bool| {
            let at = |e: &&crate::store::Entry| {
                let top = w.store.top_path(&e.top);
                e.meta.rel == name && top.is_some_and(|p| p.ends_with("second")) == second
            };
            w.entries.iter().find(at).expect("listed").key()
        };
        (row("Parking.md", false), row("Sources.md", true))
    });
    for key in [&namesake, &shared] {
        rig.ws
            .update_in(cx, |w, window, cx| w.open_entry(key, window, cx));
        cx.run_until_parked();
    }
    open_panel(&rig, cx);
    press(cx, "share-linked");
    rig.ws.update(cx, |w, cx| w.share_make(cx));
    cx.run_until_parked();
    let kept = link(cx).expect("a link");
    let url = cx
        .update(|_, cx| sharing(cx).read(cx).url(&kept.shared.link))
        .expect("its address");
    assert!(shows(&url, "Our own words"));
    assert!(!shows(&url, "PRIVATE"));
}
