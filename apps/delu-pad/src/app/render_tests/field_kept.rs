//! A comment or reply field closes only by the person. Whatever else saves (a window or app
//! switch, an autosave, a reload) keeps the words safe and leaves the field open with its words,
//! caret and keys. Only the frames the app asks for are drawn.

use gpui::Focusable;

use super::frames::asked;
use super::*;

fn forward(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    asked(cx);
}

/// A second window on the note, and the first one forward again.
fn beside(run: &mut Run) {
    let other = second(&mut run.w);
    run.other = Some(other);
    forward(&mut run.w.cx);
}

/// The other window comes forward, nothing is done there, and this one comes back.
fn there_and_back(run: &mut Run) {
    let other = run.other.as_mut().expect("a second window");
    forward(&mut other.cx);
    forward(&mut run.w.cx);
}

/// The app goes behind another one and comes back.
fn away_and_back(run: &mut Run) {
    run.w.cx.deactivate_window();
    asked(&mut run.w.cx);
    forward(&mut run.w.cx);
}

fn keys(run: &mut Run, keys: &'static str) {
    run.step(Do::Keys(keys));
}

fn typed(run: &mut Run, words: &'static str) {
    run.step(Do::Type(words));
}

/// The comment field and the reply field: its words while open, and whether it has the keys.
fn field(w: &mut Win, reply: bool) -> Option<(String, bool)> {
    let ws = w.ws.clone();
    w.cx.update(|window, cx| {
        let r = &ws.read(cx).reader;
        let (open, f) = if reply {
            (r.replying.is_some(), r.reply_field.clone())
        } else {
            (r.editing.is_some(), r.note_field.clone())
        };
        let held = f.focus_handle(cx).is_focused(window);
        open.then(|| (f.read(cx).text.to_string(), held))
    })
}

fn open_with(w: &mut Win, reply: bool, words: &str, when: &str) {
    assert_eq!(
        field(w, reply),
        Some((words.to_owned(), true)),
        "the field stays open with its words and the keys {when}"
    );
}

/// Every comment of the person's on the note, as stored.
fn stored(w: &mut Win) -> Vec<(State, String)> {
    w.ws.read_with(&w.cx, |ws, _| {
        let path = ws.reader.path.clone().expect("a note");
        let bridge = ws.reader.bridge.as_ref().expect("bridge");
        bridge
            .annotations(&path)
            .into_iter()
            .filter(|a| a.kind.is_user())
            .map(|a| (a.state, a.body))
            .collect()
    })
}

/// The words of every comment not yet sent that this window holds: made nowhere, so they are in
/// no store and no other window's margin, only in the draft.
fn drafted(w: &mut Win) -> Vec<String> {
    w.ws.read_with(&w.cx, |ws, _| {
        ws.reader
            .drafts
            .iter()
            .filter(|(id, _)| crate::delu_reader::own::is_draft_id(id))
            .map(|(_, words)| words.clone())
            .collect()
    })
}

fn open_one(body: &str) -> Vec<(State, String)> {
    vec![(State::Open, body.to_owned())]
}

/// Every line of the comment logs.
fn log_lines(w: &Win) -> usize {
    // no folder yet: no comment was ever made in this library
    std::fs::read_dir(w.dir.join(".delu/annotations"))
        .map(|dir| {
            dir.map(|e| {
                let text = std::fs::read_to_string(e.expect("a log").path()).expect("read");
                text.lines().count()
            })
            .sum()
        })
        .unwrap_or(0)
}

fn comment_on_second(cx: &mut TestAppContext) -> Run {
    let mut run = Run::start_as(cx, Has::Nothing, DESKTOP, false);
    run.step(Do::Select("second"));
    keys(&mut run, "cmd-shift-k");
    run
}

fn editing_mine(cx: &mut TestAppContext) -> Run {
    let mut run = Run::start_as(cx, Has::Yours, DESKTOP, false);
    run.step(Do::PressCard);
    keys(&mut run, "e");
    run
}

fn replying(cx: &mut TestAppContext) -> Run {
    let mut run = Run::start_as(cx, Has::Delus, DESKTOP, false);
    run.step(Do::PressCard);
    keys(&mut run, "r");
    run
}

/// The report from the Mac: one window, half typed, Finder in front, back, the next key.
#[gpui::test]
fn one_window_going_behind_and_back_leaves_every_field_open(cx: &mut TestAppContext) {
    type Start = fn(&mut TestAppContext) -> Run;
    let fields: [(Start, bool, &str, &str); 3] = [
        (comment_on_second, false, "half", "half!"),
        (replying, true, "half", "half!"),
        (editing_mine, false, " half", "my own words half!"),
    ];
    for (start, reply, half, after) in fields {
        let mut run = start(cx);
        forward(&mut run.w.cx);
        let note = run.note();
        typed(&mut run, half);
        away_and_back(&mut run);
        typed(&mut run, "!");
        open_with(&mut run.w, reply, after, "after Finder");
        assert_eq!(run.note(), note, "nothing went into the note");
        run.end();
    }
}

#[gpui::test]
fn another_window_coming_forward_leaves_the_comment_field_open(cx: &mut TestAppContext) {
    let mut run = comment_on_second(cx);
    beside(&mut run);
    let note = run.note();
    typed(&mut run, "half of a thought");
    there_and_back(&mut run);
    open_with(
        &mut run.w,
        false,
        "half of a thought",
        "after the other window",
    );
    typed(&mut run, " kept");
    open_with(&mut run.w, false, "half of a thought kept", "typing on");
    assert_eq!(run.note(), note, "nothing went into the note");
    assert_eq!(
        stored(&mut run.w),
        vec![],
        "no comment is made without Done"
    );
    assert_eq!(
        drafted(&mut run.w),
        ["half of a thought kept".to_owned()],
        "safe"
    );

    // the caret stays where it was, not only at the end
    keys(&mut run, "left");
    keys(&mut run, "left");
    there_and_back(&mut run);
    typed(&mut run, "-");
    open_with(&mut run.w, false, "half of a thought ke-pt", "at the caret");
    keys(&mut run, "enter");
    assert_eq!(field(&mut run.w, false), None, "Return closes it");
    assert_eq!(stored(&mut run.w), open_one("half of a thought ke-pt"));
    run.end();
}

/// The other way round: the field is in the window opened second.
#[gpui::test]
fn the_second_windows_comment_field_stays_open_too(cx: &mut TestAppContext) {
    let mut run = Run::start_as(cx, Has::Nothing, DESKTOP, false);
    let mut other = second(&mut run.w);
    forward(&mut other.cx);
    select_words(&other.ws, &mut other.cx, "second");
    other.cx.simulate_keystrokes("cmd-shift-k");
    asked(&mut other.cx);
    other.cx.simulate_input("theirs");
    asked(&mut other.cx);
    forward(&mut run.w.cx);
    forward(&mut other.cx);
    other.cx.simulate_input(" too");
    asked(&mut other.cx);
    open_with(&mut other, false, "theirs too", "in the second window");
    other.cx.update(|window, _| window.remove_window());
    run.end();
}

#[gpui::test]
fn the_app_going_behind_leaves_the_comment_field_open(cx: &mut TestAppContext) {
    let mut run = comment_on_second(cx);
    forward(&mut run.w.cx);
    let note = run.note();
    typed(&mut run, "half");
    away_and_back(&mut run);
    typed(&mut run, " of it");
    away_and_back(&mut run);
    open_with(&mut run.w, false, "half of it", "after the app came back");
    assert_eq!(
        stored(&mut run.w),
        vec![],
        "no comment is made without Done"
    );
    assert_eq!(drafted(&mut run.w), ["half of it".to_owned()]);
    assert_eq!(run.note(), note);
    // nothing typed since: nothing is written again
    let lines = log_lines(&run.w);
    away_and_back(&mut run);
    run.flush();
    assert_eq!(log_lines(&run.w), lines, "nothing written");
    keys(&mut run, "enter");
    assert_eq!(
        stored(&mut run.w),
        open_one("half of it"),
        "Done makes the comment"
    );
    assert_eq!(drafted(&mut run.w), Vec::<String>::new());
    run.end();
}

#[gpui::test]
fn an_empty_new_comment_waits_in_its_field_and_goes_with_it(cx: &mut TestAppContext) {
    for leave in ["escape", "enter"] {
        let mut run = comment_on_second(cx);
        beside(&mut run);
        there_and_back(&mut run);
        away_and_back(&mut run);
        open_with(&mut run.w, false, "", "while still empty");
        // nowhere else is it a comment: the other window draws no blank card
        let other = run.other.as_mut().expect("a second window");
        assert_eq!(
            stored(other),
            vec![],
            "nothing is made for words not yet written: no blank comment anywhere"
        );
        other.ws.update(&mut other.cx, |ws, cx| {
            ws.reader_refresh(cx);
            assert!(ws.reader.cards.is_empty(), "no blank card");
            assert!(ws.reader.detached.is_empty(), "nor a lost one");
        });
        keys(&mut run, leave);
        assert_eq!(field(&mut run.w, false), None);
        let left: Vec<_> = stored(&mut run.w);
        assert!(
            left.iter().all(|(state, _)| *state == State::Dismissed),
            "no empty comment left behind after {leave}: {left:?}"
        );
        run.end();
    }
}

#[gpui::test]
fn closing_the_window_is_leaving(cx: &mut TestAppContext) {
    let mut run = comment_on_second(cx);
    typed(&mut run, "done with this");
    let ws = run.w.ws.clone();
    run.w.cx.update(|_, cx| {
        ws.update(cx, |w, cx| assert!(w.save_for_close(cx, |_, _, _| {})));
    });
    assert_eq!(field(&mut run.w, false), None);
    assert_eq!(stored(&mut run.w), vec![], "closing the window is no Done");
    assert_eq!(
        drafted(&mut run.w),
        ["done with this".to_owned()],
        "its words wait as a draft"
    );
    run.end();
}

/// Reading mode saves first; it is the same note.
#[gpui::test]
fn reading_mode_is_not_leaving(cx: &mut TestAppContext) {
    let mut run = comment_on_second(cx);
    typed(&mut run, "half");
    let ws = run.w.ws.clone();
    for reading in [true, false] {
        run.w.cx.update(|window, cx| {
            ws.update(cx, |w, cx| w.set_mode(reading, window, cx));
        });
        asked(&mut run.w.cx);
        assert_eq!(
            field(&mut run.w, false).map(|f| f.0),
            Some("half".to_owned()),
            "reading {reading}"
        );
    }
    assert_eq!(stored(&mut run.w), vec![]);
    assert_eq!(drafted(&mut run.w), ["half".to_owned()]);
    run.end();
}

/// Another program adds a line to the note's file, while the app is behind or in front.
#[gpui::test]
fn a_note_changed_on_disk_leaves_the_field_open(cx: &mut TestAppContext) {
    for (reply, behind) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut run = if reply {
            replying(cx)
        } else {
            comment_on_second(cx)
        };
        forward(&mut run.w.cx);
        typed(&mut run, "half");
        if behind {
            run.w.cx.deactivate_window();
            asked(&mut run.w.cx);
        }
        let mut text = String::from_utf8(file(&mut run.w)).expect("utf-8");
        text.push_str("\nWritten by another program.\n");
        std::fs::write(run.w.dir.join("Parking.md"), &text).expect("written");
        if behind {
            forward(&mut run.w.cx);
        } else {
            // what the folder watcher's look does
            let ws = run.w.ws.clone();
            run.w.cx.update(|window, cx| {
                let id = window.window_handle().window_id();
                ws.update(cx, |ws, cx| ws.refresh_external(Some(id), cx));
            });
        }
        pump_sync(&mut run.w.cx);
        asked(&mut run.w.cx);
        let shown = run.w.ws.read_with(&run.w.cx, |ws, cx| {
            let ed = ws.editor.as_ref().expect("editor").read(cx);
            ed.core.doc.plain_text()
        });
        assert!(shown.contains("another program"), "reloaded: {shown}");
        typed(&mut run, " more");
        let when = format!("after the reload (behind {behind})");
        open_with(&mut run.w, reply, "half more", &when);
        assert_eq!(run.note(), text[text.find("# Parking").expect("title")..]);
        run.end();
    }
}

#[gpui::test]
fn a_half_typed_reply_stays_through_window_and_app_switches(cx: &mut TestAppContext) {
    let mut run = replying(cx);
    beside(&mut run);
    let note = run.note();
    typed(&mut run, "half a reply");
    there_and_back(&mut run);
    away_and_back(&mut run);
    typed(&mut run, " kept");
    open_with(&mut run.w, true, "half a reply kept", "after both switches");
    assert_eq!(run.note(), note);
    run.end();
}

#[gpui::test]
fn an_older_comment_being_edited_stays_open(cx: &mut TestAppContext) {
    let mut run = editing_mine(cx);
    beside(&mut run);
    typed(&mut run, " and more");
    there_and_back(&mut run);
    away_and_back(&mut run);
    typed(&mut run, " still");
    open_with(&mut run.w, false, "my own words and more still", "editing");
    keys(&mut run, "enter");
    assert_eq!(stored(&mut run.w), open_one("my own words and more still"));
    run.end();
}

/// A switch wrote the new words meanwhile; Esc still gives the old ones back.
#[gpui::test]
fn esc_after_a_switch_gives_the_older_comment_its_words_back(cx: &mut TestAppContext) {
    let mut run = editing_mine(cx);
    beside(&mut run);
    typed(&mut run, " never mind");
    there_and_back(&mut run);
    keys(&mut run, "escape");
    assert_eq!(field(&mut run.w, false), None);
    assert_eq!(stored(&mut run.w), open_one("my own words"));
    run.end();
}

/// Nothing typed here since the last save: the other window's newer words are not written over.
#[gpui::test]
fn another_windows_newer_words_are_not_written_over(cx: &mut TestAppContext) {
    let mut run = editing_mine(cx);
    beside(&mut run);
    let id = run.w.id.clone();
    let other = run.other.as_mut().expect("a second window");
    forward(&mut other.cx);
    other.ws.update(&mut other.cx, |ws, _| {
        let path = ws.reader.path.clone().expect("a note");
        let bridge = ws.reader.bridge.as_mut().expect("bridge");
        let id = delu_annot::AnnotationId::new(id.as_str());
        bridge
            .edit(&path, &id, "written over there")
            .expect("saved");
    });
    forward(&mut run.w.cx);
    away_and_back(&mut run);
    open_with(&mut run.w, false, "my own words", "with its own words");
    let other = run.other.as_mut().expect("a second window");
    assert_eq!(stored(other), open_one("written over there"));
    run.end();
}

#[gpui::test]
fn a_comment_deleted_elsewhere_takes_the_words_and_closes(cx: &mut TestAppContext) {
    let mut run = editing_mine(cx);
    beside(&mut run);
    typed(&mut run, " and more");
    run.step(Do::OtherWindowDeletes);
    assert_eq!(field(&mut run.w, false), None);
    assert!(text_has_keys(&mut run.w));
    assert_eq!(
        stored(&mut run.w),
        vec![(State::Dismissed, "my own words and more".to_owned())]
    );
    run.end();
}
