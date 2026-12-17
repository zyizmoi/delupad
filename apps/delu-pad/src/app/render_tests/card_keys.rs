//! A card that shows key chips has the keys, however it was picked; while the text has them no
//! chips show. A click into the text or Esc gives them back with the caret where it was, and no
//! card key ever writes into the note.

use std::path::PathBuf;

use delu_annot::State;
use gpui::{Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px};

use super::ai::pump_sync;
use super::{a_card, draw, mock_bridge, open_files, select_words};
use crate::app::Workspace;
use crate::delu_reader::bridge::Action;
use crate::shared_store::SharedStore;

const DESKTOP: (f32, f32) = (1440., 900.);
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
    /// A click on the underlined words in the text.
    Words,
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
            a_card(&ws, cx)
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
        Way::Words => {
            let at = words(w);
            click_at(w, at);
        }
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
    yours_words_e: Yours Words "e";
    yours_words_d: Yours Words "d";
    yours_second_window_e: Yours SecondWindow "e";
    yours_second_window_d: Yours SecondWindow "d";
    delus_click_a: Delus Click "a";
    delus_click_d: Delus Click "d";
    delus_click_r: Delus Click "r";
    delus_keyboard_a: Delus Keyboard "a";
    delus_keyboard_d: Delus Keyboard "d";
    delus_keyboard_r: Delus Keyboard "r";
    delus_words_a: Delus Words "a";
    delus_words_d: Delus Words "d";
    delus_words_r: Delus Words "r";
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

/// The words of a card that is already open are text like any other: a click there places the
/// caret, and typing types.
fn the_open_cards_words_take_the_caret(cx: &mut TestAppContext, kind: Kind) {
    let mut w = open(cx, kind);
    pick(&mut w, kind, Way::Words);
    assert!(margin_has_keys(&mut w), "the first press picks ({kind:?})");
    // past the double click's time, so this is a second single click
    w.cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    let at = words(&mut w);
    click_at(&mut w, at);
    assert!(
        text_has_keys(&mut w),
        "the second is in the text ({kind:?})"
    );
    no_chips(&mut w, "while the text has the keys");
    let before = text(&mut w);
    key(&mut w, "d");
    assert_eq!(
        text(&mut w).len(),
        before.len() + 1,
        "typing types ({kind:?})"
    );
    // a click on the card gives it the keys again, without closing it
    let name = format!("mn-card-{}", w.id);
    click(&mut w, &name);
    assert_eq!(
        selected(&mut w),
        Some(w.id.clone()),
        "still open ({kind:?})"
    );
    assert!(margin_has_keys(&mut w), "and it has the keys ({kind:?})");
    // and with the keys, the same click closes it
    click(&mut w, &name);
    assert_eq!(selected(&mut w), None, "({kind:?})");
}

#[gpui::test]
fn your_open_cards_words_take_the_caret(cx: &mut TestAppContext) {
    the_open_cards_words_take_the_caret(cx, Kind::Yours);
}

#[gpui::test]
fn delus_open_cards_words_take_the_caret(cx: &mut TestAppContext) {
    the_open_cards_words_take_the_caret(cx, Kind::Delus);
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

/// Fair point folds the card away; Esc still gives the keys back to the text.
#[gpui::test]
fn esc_after_a_card_has_gone_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut w = open(cx, Kind::Delus);
    pick(&mut w, Kind::Delus, Way::Click);
    w.ws.update(&mut w.cx, |ws, cx| ws.reader_act(&w.id, Action::Accept, cx));
    w.cx.run_until_parked();
    redraw(&mut w);
    key(&mut w, "escape");
    assert!(text_has_keys(&mut w), "Esc gives them back");
}
