//! Only what is drawn with its chips or its field has the keys, and only a press on it or ⌥] / ⌥[
//! asks for them. Opened any other way, and once it is not drawn, the text has them, so typing is
//! never swallowed and no card key ever writes into the note.

use std::path::PathBuf;

use delu_annot::State;
use gpui::{
    Entity, KeyDownEvent, Keystroke, Modifiers, Pixels, PlatformInput, Point, TestAppContext,
    VisualTestContext, point, px,
};

use super::ai::pump_sync;
use super::{a_card, draw, mock_bridge, open_files, select_words};
use crate::app::Workspace;
use crate::delu_reader::bridge::Action;
use crate::shared_store::SharedStore;

#[path = "keys_table.rs"]
mod table;

const DESKTOP: (f32, f32) = (1440., 900.);
/// The instant Delu's card is made at (Unix ms): see `open`.
const PINNED: u64 = 1_800_000_000_000;

const NOTE: &str = "# Parking\n\nEveryone always loves this parking quota and nobody disagrees with it at all.\n\nA second paragraph to type in.\n";

/// Whose card it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Yours,
    Delus,
    Detached,
}

/// How it was picked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// A click on the card (the Detached entry).
    Click,
    /// Alt+] and Alt+[, which step Delu's cards and the Detached entries (not your own comments).
    Keyboard,
    /// A click on the card in a second window on the same note.
    SecondWindow,
}

/// One window, its own context.
struct Win {
    ws: Entity<Workspace>,
    cx: VisualTestContext,
    dir: PathBuf,
    id: String,
}

fn selector(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn drawn(w: &mut Win, name: &str) -> bool {
    w.cx.debug_bounds(selector(name.to_owned())).is_some()
}

fn redraw(w: &mut Win) {
    draw(&mut w.cx, &w.ws, DESKTOP);
}

fn click_at(w: &mut Win, at: Point<Pixels>) {
    w.cx.simulate_click(at, Modifiers::none());
    w.cx.run_until_parked();
    redraw(w);
}

fn click(w: &mut Win, name: &str) {
    let at =
        w.cx.debug_bounds(selector(name.to_owned()))
            .unwrap_or_else(|| panic!("{name} is drawn"));
    click_at(w, at.center());
}

fn key(w: &mut Win, keys: &str) {
    w.cx.simulate_keystrokes(keys);
    w.cx.run_until_parked();
    redraw(w);
}

/// A window on the note with one card of this kind, standing closed, the keys in the text.
fn open(cx: &mut TestAppContext, kind: Kind) -> Win {
    let (ws, cx) = open_files(cx, &[("Parking".to_owned(), NOTE.to_owned())]);
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, DESKTOP);
    let id = match kind {
        Kind::Delus => {
            mock_bridge(&ws, cx);
            // A card younger than the margin's freshness window arrives with a drift, and the
            // window runs on the wall clock: on a loaded machine it would end between two steps
            // of a test. The card is made at one pinned instant and the test then stands a minute
            // later, so every step sees it settled.
            crate::clock::set_unix_ms(PINNED);
            let id = a_card(&ws, cx);
            crate::clock::set_unix_ms(PINNED + 60_000);
            id
        }
        Kind::Yours | Kind::Detached => {
            select_words(&ws, cx, "quota");
            cx.simulate_keystrokes("cmd-shift-k");
            cx.run_until_parked();
            draw(cx, &ws, DESKTOP);
            let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
            field.update(cx, |f, cx| f.set_text("my own words", cx));
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            draw(cx, &ws, DESKTOP);
            ws.read_with(cx, |w, _| w.reader.cards[0].id.clone())
        }
    };
    if kind == Kind::Detached {
        select_words(&ws, cx, "quota");
        cx.simulate_keystrokes("backspace");
        pump_sync(cx);
        ws.update(cx, |w, _| w.reader.detached_open = true);
    }
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_select(None, window, cx)));
    pump_sync(cx);
    draw(cx, &ws, DESKTOP);
    let id = if kind == Kind::Detached {
        ws.read_with(cx, |w, _| {
            assert_eq!(w.reader.detached.len(), 1, "setup: one entry");
            w.reader.detached[0].id.clone()
        })
    } else {
        id
    };
    let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
    Win {
        ws,
        cx: cx.clone(),
        dir,
        id,
    }
}

fn second(first: &mut Win) -> Win {
    let mut app = first.cx.cx.clone();
    let (ws, cx) = app.add_window_view(Workspace::new);
    let mut cx = cx.clone();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let note = w.entries.iter().find(|e| e.meta.rel == "Parking.md");
            let note = note.map(|e| e.id.clone()).expect("the note is listed");
            w.open(&note, window, cx);
        })
    });
    cx.run_until_parked();
    ws.update(&mut cx, |w, _| {
        w.reader.window_active = true;
        w.reader.detached_open = true;
    });
    let mut w = Win {
        ws,
        cx,
        dir: first.dir.clone(),
        id: first.id.clone(),
    };
    redraw(&mut w);
    w
}

/// The words the card marks, on screen.
fn words(w: &mut Win) -> Point<Pixels> {
    let id = w.id.clone();
    w.ws.read_with(&w.cx, |ws, cx| {
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        let painted = ed.margin.painted.borrow();
        painted.get(&id).expect("the words are underlined")[0].center()
    })
}

/// A spot in the second paragraph, past its last word: a click there puts the caret at its end.
fn elsewhere(w: &mut Win) -> Point<Pixels> {
    w.ws.read_with(&w.cx, |ws, cx| {
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        let mut last = None;
        ed.core.doc.for_each_block(|b| {
            if b.text.text.starts_with("A second") {
                last = Some(b.id);
            }
        });
        let bounds = ed.block_bounds.borrow()[&last.expect("the paragraph")];
        point(bounds.right() - px(4.), bounds.center().y)
    })
}

fn pick(w: &mut Win, kind: Kind, way: Way) {
    match way {
        Way::Click | Way::SecondWindow => {
            let what = if kind == Kind::Detached {
                "detached-item"
            } else {
                "mn-card"
            };
            let name = format!("{what}-{}", w.id);
            click(w, &name);
        }
        // Delu's cards come first, then the Detached entries: the way back starts at the last
        Way::Keyboard => key(
            w,
            if kind == Kind::Detached {
                "alt-["
            } else {
                "alt-]"
            },
        ),
    }
}

fn selected(w: &mut Win) -> Option<String> {
    w.ws.read_with(&w.cx, |ws, _| ws.reader.selected.clone())
}

fn margin_has_keys(w: &mut Win) -> bool {
    w.cx.update(|window, cx| w.ws.read(cx).reader.focus.is_focused(window))
}

fn text_has_keys(w: &mut Win) -> bool {
    w.cx.update(|window, cx| {
        let ws = w.ws.read(cx);
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        ed.focus.is_focused(window)
    })
}

fn caret(w: &mut Win) -> (u64, usize) {
    w.ws.read_with(&w.cx, |ws, cx| {
        let head = ws.editor.as_ref().expect("editor").read(cx).core.sel.head;
        (head.block.0, head.offset)
    })
}

fn text(w: &mut Win) -> String {
    w.ws.read_with(&w.cx, |ws, cx| {
        let mut out = String::new();
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        ed.core.doc.for_each_block(|b| {
            out.push_str(&b.text.text);
            out.push('\n');
        });
        out
    })
}

fn file(w: &mut Win) -> Vec<u8> {
    pump_sync(&mut w.cx);
    std::fs::read(w.dir.join("Parking.md")).expect("the note")
}

/// The key chips the card of this kind shows, as (key, the button that wears it).
fn chips(kind: Kind) -> &'static [(&'static str, &'static str)] {
    match kind {
        Kind::Yours => &[("e", "own-edit"), ("d", "own-delete")],
        Kind::Delus => &[
            ("a", "note-accept"),
            ("d", "note-dismiss"),
            ("r", "note-argue"),
        ],
        Kind::Detached => &[("r", "detached-reattach"), ("d", "detached-delete")],
    }
}

const ALL_BUTTONS: [&str; 7] = [
    "own-edit",
    "own-delete",
    "note-accept",
    "note-dismiss",
    "note-argue",
    "detached-reattach",
    "detached-delete",
];

/// The name of a button's key cap (the Detached buttons are named for their entry).
fn chip(w: &Win, button: &str) -> String {
    match button {
        "detached-reattach" => format!("kbd-reattach-{}", w.id),
        "detached-delete" => format!("kbd-drop-{}", w.id),
        button => format!("kbd-{button}"),
    }
}

fn no_chips(w: &mut Win, when: &str) {
    for button in ALL_BUTTONS {
        let cap = chip(w, button);
        assert!(!drawn(w, &cap), "{cap} shows {when}");
    }
}

fn state(w: &mut Win) -> Option<State> {
    let id = w.id.clone();
    w.ws.read_with(&w.cx, |ws, _| {
        let path = ws.reader.path.clone()?;
        let bridge = ws.reader.bridge.as_ref()?;
        let found = bridge
            .annotations(&path)
            .into_iter()
            .find(|a| a.id.as_str() == id);
        found.map(|a| a.state)
    })
}

fn case(cx: &mut TestAppContext, kind: Kind, way: Way, pressed: &str) {
    let mut first = open(cx, kind);
    let mut other;
    let w = if way == Way::SecondWindow {
        other = second(&mut first);
        // the app's windows share one set of settings: an AI set up for one is set up for both
        // (with none, Argue back leads to Set up instead)
        if kind == Kind::Delus {
            mock_bridge(&other.ws, &mut other.cx);
        }
        &mut other
    } else {
        &mut first
    };
    let at = format!("({kind:?} by {way:?})");
    // a re-attach needs words selected in the note first
    if kind == Kind::Detached && pressed == "r" {
        select_words(&w.ws, &mut w.cx, "second paragraph");
        redraw(w);
    }
    let note = file(w);
    let words_before = text(w);
    pick(w, kind, way);
    assert_eq!(selected(w), Some(w.id.clone()), "picked {at}");
    assert!(margin_has_keys(w), "the card has the keys {at}");
    for (_, button) in chips(kind) {
        let cap = chip(w, button);
        assert!(drawn(w, &cap), "{button} chip {at}");
    }

    key(w, pressed);
    let replying = w.ws.read_with(&w.cx, |ws, _| ws.reader.replying.clone());
    let editing = w.ws.read_with(&w.cx, |ws, _| ws.reader.editing.clone());
    let detached = w.ws.read_with(&w.cx, |ws, _| ws.reader.detached.len());
    let id = w.id.clone();
    match (kind, pressed) {
        (Kind::Yours, "e") => {
            assert_eq!(editing, Some(id), "E edits {at}");
            no_chips(w, "while the comment's field has the keys");
        }
        (Kind::Yours | Kind::Detached, "d") => {
            assert!(drawn(w, &format!("deleted-line-{id}")), "D deletes {at}");
        }
        (Kind::Delus, "a") => assert_eq!(state(w), Some(State::Accepted), "A {at}"),
        (Kind::Delus, "d") => assert_eq!(state(w), Some(State::Dismissed), "D {at}"),
        (Kind::Delus, "r") => {
            assert_eq!(replying, Some(id), "R replies {at}");
            no_chips(w, "while the reply field has the keys");
        }
        (Kind::Detached, "r") => assert_eq!(detached, 0, "R re-attaches {at}"),
        _ => unreachable!("not a chip"),
    }
    assert_eq!(text(w), words_before, "nothing typed into the note {at}");
    assert_eq!(file(w), note, "the note's file is unchanged {at}");
}

macro_rules! cases {
    ($($name:ident: $kind:ident $way:ident $key:literal;)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            case(cx, Kind::$kind, Way::$way, $key);
        }
    )*};
}

cases! {
    yours_click_e: Yours Click "e";
    yours_click_d: Yours Click "d";
    yours_second_window_e: Yours SecondWindow "e";
    yours_second_window_d: Yours SecondWindow "d";
    delus_click_a: Delus Click "a";
    delus_click_d: Delus Click "d";
    delus_click_r: Delus Click "r";
    delus_keyboard_a: Delus Keyboard "a";
    delus_keyboard_d: Delus Keyboard "d";
    delus_keyboard_r: Delus Keyboard "r";
    delus_second_window_a: Delus SecondWindow "a";
    delus_second_window_d: Delus SecondWindow "d";
    delus_second_window_r: Delus SecondWindow "r";
    detached_click_r: Detached Click "r";
    detached_click_d: Detached Click "d";
    detached_keyboard_r: Detached Keyboard "r";
    detached_keyboard_d: Detached Keyboard "d";
    detached_second_window_r: Detached SecondWindow "r";
    detached_second_window_d: Detached SecondWindow "d";
}

/// Picked, then a click into the text: the chips go, typing types where the click was.
fn click_into_the_text(cx: &mut TestAppContext, kind: Kind) {
    let mut w = open(cx, kind);
    pick(&mut w, kind, Way::Click);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    assert!(text_has_keys(&mut w), "the text has the keys ({kind:?})");
    no_chips(&mut w, "while the text has the keys");
    key(&mut w, "d a e r");
    assert!(
        text(&mut w).contains("to type in.daer\n"),
        "typing types ({kind:?}): {}",
        text(&mut w)
    );
}

/// Picked, then Esc: the text has the keys again, the caret where it was.
fn esc_gives_them_back(cx: &mut TestAppContext, kind: Kind) {
    let mut w = open(cx, kind);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    let was = caret(&mut w);
    pick(&mut w, kind, Way::Click);
    assert!(margin_has_keys(&mut w), "the card has the keys ({kind:?})");
    key(&mut w, "escape");
    assert!(text_has_keys(&mut w), "Esc gives them back ({kind:?})");
    no_chips(&mut w, "after Esc");
    assert_eq!(caret(&mut w), was, "the caret is where it was ({kind:?})");
    key(&mut w, "d");
    assert!(text(&mut w).contains("to type in.d\n"), "{}", text(&mut w));
}

#[gpui::test]
fn a_click_into_the_text_types_after_your_card(cx: &mut TestAppContext) {
    click_into_the_text(cx, Kind::Yours);
}

#[gpui::test]
fn a_click_into_the_text_types_after_delus_card(cx: &mut TestAppContext) {
    click_into_the_text(cx, Kind::Delus);
}

#[gpui::test]
fn a_click_into_the_text_types_after_a_detached_entry(cx: &mut TestAppContext) {
    click_into_the_text(cx, Kind::Detached);
}

#[gpui::test]
fn esc_gives_the_keys_back_from_your_card(cx: &mut TestAppContext) {
    esc_gives_them_back(cx, Kind::Yours);
}

#[gpui::test]
fn esc_gives_the_keys_back_from_delus_card(cx: &mut TestAppContext) {
    esc_gives_them_back(cx, Kind::Delus);
}

#[gpui::test]
fn esc_gives_the_keys_back_from_a_detached_entry(cx: &mut TestAppContext) {
    esc_gives_them_back(cx, Kind::Detached);
}

/// A press on a card's words is a press into the text, the first as much as the second: the card
/// opens, the caret lands there and typing types. A press on the card gives it the keys, the next
/// one shuts it.
fn the_cards_words_take_the_caret(cx: &mut TestAppContext, kind: Kind) {
    let mut w = open(cx, kind);
    let note = file(&mut w);
    for press in ["first", "second"] {
        // past the double click's time, so each is a single click
        w.cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        let at = words(&mut w);
        click_at(&mut w, at);
        assert_eq!(selected(&mut w), Some(w.id.clone()), "open ({press})");
        assert!(text_has_keys(&mut w), "the text has the keys ({press})");
        no_chips(&mut w, "while the text has the keys");
    }
    assert_eq!(file(&mut w), note);
    let name = format!("mn-card-{}", w.id);
    click(&mut w, &name);
    assert_eq!(selected(&mut w), Some(w.id.clone()), "still open");
    assert!(margin_has_keys(&mut w), "and it has the keys");
    click(&mut w, &name);
    assert_eq!(
        selected(&mut w),
        None,
        "with the keys, the same press shuts it"
    );
}

#[gpui::test]
fn your_cards_words_take_the_caret(cx: &mut TestAppContext) {
    the_cards_words_take_the_caret(cx, Kind::Yours);
}

#[gpui::test]
fn delus_cards_words_take_the_caret(cx: &mut TestAppContext) {
    the_cards_words_take_the_caret(cx, Kind::Delus);
}

/// Undo on a gone card is no press into the text.
#[gpui::test]
fn undo_leaves_the_caret_put(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Delus);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    let was = caret(&mut w);
    pick(&mut w, Kind::Delus, Way::Click);
    key(&mut w, "d");
    click(&mut w, "note-undo");
    assert_eq!(state(&mut w), Some(State::Open), "setup: undone");
    assert_eq!(caret(&mut w), was, "the caret stays put");
}

/// Alt+] walks to a Detached entry over Delu's card without losing the words selected for it.
#[gpui::test]
fn alt_right_bracket_leaves_the_caret_put(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Delus);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    let was = caret(&mut w);
    key(&mut w, "alt-]");
    assert_eq!(selected(&mut w), Some(w.id.clone()), "setup: Delu's card");
    assert_eq!(caret(&mut w), was, "the caret stays put");
    key(&mut w, "escape");
    assert_eq!(caret(&mut w), was);
}

/// A saved comment hands the keys to the text: its card stays open and shows no chips.
#[gpui::test]
fn a_comment_just_saved_shows_no_chips(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Yours);
    pick(&mut w, Kind::Yours, Way::Click);
    key(&mut w, "e");
    key(&mut w, "enter");
    assert_eq!(selected(&mut w), Some(w.id.clone()), "the card stays open");
    assert!(text_has_keys(&mut w), "the text has the keys");
    no_chips(&mut w, "after the comment is saved");
}

/// Esc in the reply field gives the keys back to its card, a second one to the text.
#[gpui::test]
fn esc_leaves_a_reply_for_its_card_and_then_the_text(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Delus);
    pick(&mut w, Kind::Delus, Way::Click);
    key(&mut w, "r");
    key(&mut w, "escape");
    assert!(margin_has_keys(&mut w), "the card has the keys");
    assert!(drawn(&mut w, "kbd-note-accept"), "and says so");
    key(&mut w, "escape");
    assert!(text_has_keys(&mut w), "then the text");
    no_chips(&mut w, "after Esc");
}

/// Where the next letters go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Keys {
    /// To the card: chips show, nothing reaches the note.
    Card,
    /// Into the note at the caret.
    Text,
}

/// Every way a card gets opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Open {
    /// A press on the card or the Detached entry.
    Card,
    /// The same in a second window.
    SecondWindowCard,
    /// ⌥]
    NextKey,
    /// ⌥[
    PreviousKey,
    /// A press on its underlined or highlighted words.
    Words,
    /// The same in a second window.
    SecondWindowWords,
    /// The bar's Delu button.
    Button,
    /// The "n comments" pill, which is that button beside the text.
    Pill,
    /// Return after writing the comment.
    Saved,
}

/// Types `what` and says it went into the note at the caret, and nowhere else: the file differs
/// by those letters only.
fn types_into_the_note(w: &mut Win, what: &str, when: &str) {
    assert!(text_has_keys(w), "the text has the keys {when}");
    no_chips(w, when);
    w.ws.update(&mut w.cx, |ws, cx| assert!(ws.flush(cx), "saved {when}"));
    let before = String::from_utf8(file(w)).expect("utf-8");
    let at = caret(w);
    w.cx.simulate_input(what);
    w.cx.run_until_parked();
    redraw(w);
    assert_eq!(
        caret(w),
        (at.0, at.1 + what.len()),
        "typed at the caret {when}"
    );
    w.ws.update(&mut w.cx, |ws, cx| assert!(ws.flush(cx), "saved {when}"));
    let after = String::from_utf8(file(w)).expect("utf-8");
    // the first save after a comment may add the note's id line
    let body = |s: &str| s[s.find("# Parking").expect("the title")..].to_owned();
    let (before, after) = (body(&before), body(&after));
    assert_eq!(after.len(), before.len() + what.len(), "{after} {when}");
    assert_eq!(after.replacen(what, "", 1), before, "only those {when}");
}

/// The comment of this case as it is stored.
fn comment(w: &mut Win) -> Option<(State, String)> {
    let id = w.id.clone();
    w.ws.read_with(&w.cx, |ws, _| {
        let path = ws.reader.path.clone()?;
        let bridge = ws.reader.bridge.as_ref()?;
        let found = bridge
            .annotations(&path)
            .into_iter()
            .find(|a| a.id.as_str() == id);
        found.map(|a| (a.state, a.body))
    })
}

fn opens(cx: &mut TestAppContext, kind: Kind, how: Open, keys: Keys) {
    let mut first = open(cx, kind);
    let at = elsewhere(&mut first);
    click_at(&mut first, at);
    let mut other;
    let w = if matches!(how, Open::SecondWindowCard | Open::SecondWindowWords) {
        other = second(&mut first);
        let at = elsewhere(&mut other);
        click_at(&mut other, at);
        &mut other
    } else {
        &mut first
    };
    let when = format!("({kind:?} by {how:?})");
    let stored = comment(w);
    match how {
        Open::Card | Open::SecondWindowCard => pick(w, kind, Way::Click),
        Open::NextKey => key(w, "alt-]"),
        Open::PreviousKey => key(w, "alt-["),
        Open::Words | Open::SecondWindowWords => {
            let at = words(w);
            click_at(w, at);
        }
        Open::Button | Open::Pill => {
            w.cx.update(|window, cx| {
                w.ws.update(cx, |ws, cx| match how {
                    Open::Button => ws.reader_toggle_margin(window, cx),
                    _ => ws.reader_toggle_notes(window, cx),
                })
            });
            w.cx.run_until_parked();
            redraw(w);
        }
        Open::Saved => {
            pick(w, kind, Way::Click);
            key(w, "e");
            key(w, "enter");
        }
    }
    assert_eq!(selected(w), Some(w.id.clone()), "open {when}");
    match keys {
        Keys::Card => {
            assert!(margin_has_keys(w), "the card has the keys {when}");
            for (_, button) in chips(kind) {
                let cap = chip(w, button);
                assert!(drawn(w, &cap), "{button} chip {when}");
            }
            let (note, words_before) = (file(w), text(w));
            w.cx.simulate_input("zq");
            w.cx.run_until_parked();
            assert_eq!(text(w), words_before, "nothing typed {when}");
            assert_eq!(file(w), note, "{when}");
        }
        Keys::Text => types_into_the_note(w, "zq", &when),
    }
    kept(w, stored, keys, &when);
}

/// The comment's words are as they were and it still stands. Typing into its paragraph may mark
/// it "text changed" or set it apart as Detached: that is the note changing, not the comment.
fn kept(w: &mut Win, stored: Option<(State, String)>, keys: Keys, when: &str) {
    let now = comment(w);
    if keys == Keys::Card {
        assert_eq!(now, stored, "the comment is as it was {when}");
        return;
    }
    let (state, body) = now.expect("the comment is there");
    assert_ne!(state, State::Dismissed, "{when}");
    assert_eq!(Some(body), stored.map(|(_, body)| body), "{when}");
}

macro_rules! opens {
    ($($name:ident: $kind:ident $how:ident $keys:ident;)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            opens(cx, Kind::$kind, Open::$how, Keys::$keys);
        }
    )*};
}

// ⌥] and ⌥[ step Delu's cards and the Detached entries, never your own comment
opens! {
    opens_yours_by_card: Yours Card Card;
    opens_yours_by_card_in_a_second_window: Yours SecondWindowCard Card;
    opens_yours_by_its_words: Yours Words Text;
    opens_yours_by_its_words_in_a_second_window: Yours SecondWindowWords Text;
    opens_yours_by_the_button: Yours Button Text;
    opens_yours_by_the_pill: Yours Pill Text;
    opens_yours_by_saving_it: Yours Saved Text;
    opens_delus_by_card: Delus Card Card;
    opens_delus_by_card_in_a_second_window: Delus SecondWindowCard Card;
    opens_delus_by_the_next_key: Delus NextKey Card;
    opens_delus_by_the_previous_key: Delus PreviousKey Card;
    opens_delus_by_its_words: Delus Words Text;
    opens_delus_by_its_words_in_a_second_window: Delus SecondWindowWords Text;
    opens_delus_by_the_button: Delus Button Text;
    opens_delus_by_the_pill: Delus Pill Text;
    opens_detached_by_card: Detached Card Card;
    opens_detached_by_the_previous_key: Detached PreviousKey Card;
}

/// Every way the card that has the keys goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Goes {
    /// Its letter: D (delete, dismiss) or A (fair point).
    Key(&'static str),
    /// Its button.
    Button(&'static str),
    /// Another window deletes or dismisses it.
    OtherWindow,
    /// The note's comments reload without it.
    Reload,
    /// Another window takes it while the field on it has the keys.
    OtherWindowUnder(&'static str),
    /// The margin is put away (focus mode).
    FocusMode,
}

fn goes(cx: &mut TestAppContext, kind: Kind, how: Goes) {
    let mut w = open(cx, kind);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    let was = caret(&mut w);
    let mut other =
        matches!(how, Goes::OtherWindow | Goes::OtherWindowUnder(_)).then(|| second(&mut w));
    pick(&mut w, kind, Way::Click);
    assert!(margin_has_keys(&mut w), "setup: the card has the keys");
    let when = format!("({kind:?} gone by {how:?})");
    let id = w.id.clone();
    let take = |other: &mut Win| {
        let id = id.clone();
        other.ws.update(&mut other.cx, |ws, cx| match kind {
            Kind::Delus => ws.reader_act(&id, Action::Dismiss, cx),
            _ => ws.reader_delete(&id, cx),
        });
        other.cx.run_until_parked();
    };
    match how {
        Goes::Key(letter) => key(&mut w, letter),
        Goes::Button(name) => click(&mut w, name),
        Goes::OtherWindow => take(other.as_mut().expect("a second window")),
        Goes::OtherWindowUnder(letter) => {
            key(&mut w, letter);
            assert!(
                !text_has_keys(&mut w) && !margin_has_keys(&mut w),
                "setup: a field"
            );
            take(other.as_mut().expect("a second window"));
        }
        Goes::Reload => {
            w.ws.update(&mut w.cx, |ws, cx| {
                let path = ws.reader.path.clone().expect("a note");
                let bridge = ws.reader.bridge.as_mut().expect("bridge");
                bridge
                    .remove(&path, &delu_annot::AnnotationId::new(id.as_str()))
                    .expect("removed");
                ws.reader_refresh(cx);
            });
            w.cx.run_until_parked();
        }
        Goes::FocusMode => {
            w.cx.update(|window, cx| w.ws.update(cx, |ws, cx| ws.toggle_focus(window, cx)));
            w.cx.run_until_parked();
        }
    }
    redraw(&mut w);
    assert!(
        text_has_keys(&mut w),
        "the keys are the text's again {when}"
    );
    assert_eq!(caret(&mut w), was, "the caret is where it was {when}");
    types_into_the_note(&mut w, "zq", &when);
    // and still after the offer's end, when no card or line is left
    w.cx.executor()
        .advance_clock(std::time::Duration::from_secs(9));
    w.cx.run_until_parked();
    redraw(&mut w);
    types_into_the_note(&mut w, "jk", &when);
}

macro_rules! goes {
    ($($name:ident: $kind:ident $how:expr;)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            goes(cx, Kind::$kind, $how);
        }
    )*};
}

goes! {
    yours_goes_by_d: Yours Goes::Key("d");
    yours_goes_by_backspace: Yours Goes::Key("backspace");
    yours_goes_by_its_button: Yours Goes::Button("own-delete");
    yours_goes_in_another_window: Yours Goes::OtherWindow;
    yours_goes_in_a_reload: Yours Goes::Reload;
    yours_goes_from_under_its_field: Yours Goes::OtherWindowUnder("e");
    yours_goes_with_the_margin: Yours Goes::FocusMode;
    delus_goes_by_d: Delus Goes::Key("d");
    delus_goes_by_a: Delus Goes::Key("a");
    delus_goes_by_dismiss: Delus Goes::Button("kbd-note-dismiss");
    delus_goes_by_fair_point: Delus Goes::Button("kbd-note-accept");
    delus_goes_in_another_window: Delus Goes::OtherWindow;
    delus_goes_in_a_reload: Delus Goes::Reload;
    delus_goes_from_under_its_reply: Delus Goes::OtherWindowUnder("r");
    delus_goes_with_the_margin: Delus Goes::FocusMode;
    detached_goes_by_d: Detached Goes::Key("d");
    detached_goes_by_its_button: Detached Goes::Button("detached-delete");
    detached_goes_in_a_reload: Detached Goes::Reload;
}

/// The check's probes: the words you commented on, clicked, then typed at.
#[gpui::test]
fn typing_at_your_commented_words_changes_the_note_not_the_comment(cx: &mut TestAppContext) {
    for probe in ["the end", "d"] {
        let mut w = open(cx, Kind::Yours);
        let at = words(&mut w);
        click_at(&mut w, at);
        let stored = comment(&mut w);
        types_into_the_note(&mut w, probe, "(at the commented words)");
        kept(&mut w, stored, Keys::Text, probe);
        w.cx.update(|window, _| window.remove_window());
    }
}

/// A plain highlight has no card to take the keys.
#[gpui::test]
fn typing_at_highlighted_words_changes_the_note(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Yours);
    select_words(&w.ws, &mut w.cx, "A second paragraph to type in.");
    w.cx.update(|window, cx| w.ws.update(cx, |ws, cx| ws.reader_highlight(window, cx)));
    w.cx.run_until_parked();
    redraw(&mut w);
    let at = w.ws.read_with(&w.cx, |ws, cx| {
        assert_eq!(ws.reader.highlights.len(), 1, "setup: highlighted");
        let ed = ws.editor.as_ref().expect("editor").read(cx);
        let bounds = ed.block_bounds.borrow()[&ed.core.sel.head.block];
        point(bounds.left() + px(60.), bounds.center().y)
    });
    click_at(&mut w, at);
    types_into_the_note(&mut w, "zq", "(at highlighted words)");
}

/// A card letter still held when its card goes types nothing into the note.
#[gpui::test]
fn a_held_d_types_nothing_once_its_card_has_gone(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Yours);
    pick(&mut w, Kind::Yours, Way::Click);
    let (note, words_before) = (file(&mut w), text(&mut w));
    let d = Keystroke::parse("d").expect("a keystroke");
    for is_held in [false, true, true, true] {
        let event = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: d.clone(),
            is_held,
            prefer_character_input: false,
        });
        w.cx.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        w.cx.run_until_parked();
    }
    redraw(&mut w);
    assert!(text_has_keys(&mut w), "the text has the keys");
    assert_eq!(text(&mut w), words_before, "nothing typed");
    assert_eq!(file(&mut w), note);
}

/// A press beside the cards, and Undo, are no press on a card: the keys stay in the text.
#[gpui::test]
fn undo_and_a_press_beside_the_cards_leave_the_keys_in_the_text(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Yours);
    let at = elsewhere(&mut w);
    click_at(&mut w, at);
    let words_at = words(&mut w);
    click_at(&mut w, words_at);
    let card =
        w.cx.debug_bounds(selector(format!("mn-card-{}", w.id)))
            .expect("the card");
    click_at(&mut w, point(card.center().x, card.bottom() + px(200.)));
    assert!(text_has_keys(&mut w), "a press beside the cards");
    click(&mut w, "own-delete");
    click(&mut w, "note-undo");
    types_into_the_note(&mut w, "zq", "(after Undo)");
}

const PHONE: (f32, f32) = (390., 844.);

/// The phone: a touch screen, the margin a glyph gutter, the card a bottom sheet.
fn phone(cx: &mut TestAppContext, kind: Kind) -> Win {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let mut w = open(cx, kind);
    phone_redraw(&mut w);
    // the sheet covers the foot of the screen, the caret sits above it
    let at = elsewhere(&mut w);
    phone_click_at(&mut w, at);
    w
}

fn phone_done(w: &mut Win) {
    crate::design::motion::freeze(None);
    w.cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

fn phone_redraw(w: &mut Win) {
    draw(&mut w.cx, &w.ws, PHONE);
}

fn phone_click_at(w: &mut Win, at: Point<Pixels>) {
    w.cx.simulate_click(at, Modifiers::none());
    w.cx.run_until_parked();
    phone_redraw(w);
    phone_redraw(w);
}

fn phone_click(w: &mut Win, name: &str) {
    let at =
        w.cx.debug_bounds(selector(name.to_owned()))
            .unwrap_or_else(|| panic!("{name} is drawn"));
    phone_click_at(w, at.center());
}

/// [`types_into_the_note`] at the phone's size.
fn phone_types(w: &mut Win, what: &str, when: &str) {
    assert!(text_has_keys(w), "the text has the keys {when}");
    let (before, at) = (text(w), caret(w));
    w.cx.simulate_input(what);
    w.cx.run_until_parked();
    phone_redraw(w);
    assert_eq!(caret(w), (at.0, at.1 + what.len()), "at the caret {when}");
    assert_eq!(text(w).replacen(what, "", 1), before, "{when}");
}

#[gpui::test]
fn the_phones_words_and_pill_leave_the_keys_in_the_text(cx: &mut TestAppContext) {
    for kind in [Kind::Yours, Kind::Delus] {
        for pill in [false, true] {
            let mut w = phone(cx, kind);
            let stored = comment(&mut w);
            if pill {
                w.cx.update(|window, cx| {
                    w.ws.update(cx, |ws, cx| ws.reader_toggle_notes(window, cx))
                });
                w.cx.run_until_parked();
                phone_redraw(&mut w);
            } else {
                let at = words(&mut w);
                phone_click_at(&mut w, at);
            }
            assert!(drawn(&mut w, "touch-sheet"), "the sheet is up ({kind:?})");
            phone_types(&mut w, "zq", "(under the sheet)");
            kept(&mut w, stored, Keys::Text, "(phone)");
            phone_done(&mut w);
            w.cx.update(|window, _| window.remove_window());
        }
    }
}

/// The sheet shows no chips, so neither the glyph nor a press on it takes the keys.
#[gpui::test]
fn the_phones_glyph_and_sheet_leave_the_keys_in_the_text(cx: &mut TestAppContext) {
    for kind in [Kind::Yours, Kind::Delus] {
        let mut w = phone(cx, kind);
        let stored = comment(&mut w);
        phone_click(&mut w, "glyph-hit");
        assert!(drawn(&mut w, "touch-sheet"), "the glyph opens the card");
        phone_types(&mut w, "z", "after the glyph");
        // a press on the card itself, away from its buttons
        let sheet = w.cx.debug_bounds("touch-sheet").expect("the sheet");
        phone_click_at(&mut w, point(sheet.left() + px(8.), sheet.center().y));
        phone_types(&mut w, "x", "after a press on the sheet");
        kept(&mut w, stored, Keys::Text, "(phone)");
        phone_done(&mut w);
        w.cx.update(|window, _| window.remove_window());
    }
}

/// The card deleted or dismissed in the sheet: the text has the keys while the Undo line stands
/// and after the sheet has closed.
#[gpui::test]
fn the_phones_gone_card_gives_the_keys_back(cx: &mut TestAppContext) {
    for (kind, button) in [(Kind::Yours, "own-delete"), (Kind::Delus, "act-dismiss")] {
        let mut w = phone(cx, kind);
        phone_click(&mut w, "glyph-hit");
        phone_click(&mut w, button);
        phone_types(&mut w, "zq", "(the line standing)");
        w.cx.executor()
            .advance_clock(std::time::Duration::from_secs(9));
        w.cx.run_until_parked();
        phone_redraw(&mut w);
        phone_redraw(&mut w);
        assert!(
            !drawn(&mut w, "touch-sheet"),
            "the sheet has closed ({kind:?})"
        );
        phone_types(&mut w, "jk", "(the sheet closed)");
        phone_done(&mut w);
        w.cx.update(|window, _| window.remove_window());
    }
}
