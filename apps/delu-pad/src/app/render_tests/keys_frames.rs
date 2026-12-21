//! The table again with nothing forced: a frame is drawn only for what the app marks as changed,
//! as on every platform. And with the next letters sent at once after the action, before any frame.

use gpui::{Keystroke, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};

use super::*;

pub(super) use crate::app::render_tests::asked;

fn type_keys(window: &mut gpui::Window, cx: &mut gpui::App, keys: &[&'static str]) {
    for key in keys {
        window.dispatch_keystroke(Keystroke::parse(key).expect("a key"), cx);
    }
}

impl Run {
    /// Whether this step is an action that itself takes a card away, so the keys are the text's
    /// before any frame. A card that goes by itself (another window, a reload) waits for one.
    fn takes_a_card_away(row: &Row) -> bool {
        let to_note = matches!(row.to, To::Note(_));
        // Return and Esc in a field are the field's own events, run once the key's turn ends
        if row.steps.iter().any(|s| matches!(s, Do::Keys("r" | "e"))) {
            return false;
        }
        match row.steps.last() {
            Some(Do::Press("own-delete" | "detached-head" | "sheet-close")) => true,
            Some(Do::Keys("d" | "a")) => to_note,
            // Esc and a second press on a card, and focus mode over one; not a field's
            Some(Do::Keys("escape") | Do::PressCard | Do::FocusMode) => {
                to_note && !matches!(row.has, Has::Nothing)
            }
            _ => false,
        }
    }

    /// The action and `zq` in one turn, so no frame and no deferred work comes between them.
    fn act_and_type(&mut self, step: Do) {
        match step {
            Do::PressCard | Do::Press(_) => {
                let name = match step {
                    Do::Press(name) => name.to_owned(),
                    _ => format!("mn-card-{}", self.w.id),
                };
                let name = if name.starts_with("mn-card-") && !drawn(&mut self.w, &name) {
                    format!("detached-item-{}", self.w.id)
                } else {
                    name
                };
                self.wait();
                let at = self
                    .w
                    .cx
                    .debug_bounds(selector(name.clone()))
                    .unwrap_or_else(|| panic!("{name} is drawn"))
                    .center();
                self.w.cx.update(|window, cx| {
                    let down = MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        click_count: 1,
                        ..Default::default()
                    };
                    window.dispatch_event(PlatformInput::MouseDown(down), cx);
                    let up = MouseUpEvent {
                        button: MouseButton::Left,
                        position: at,
                        click_count: 1,
                        ..Default::default()
                    };
                    window.dispatch_event(PlatformInput::MouseUp(up), cx);
                    type_keys(window, cx, &["z", "q"]);
                });
            }
            Do::Keys(key) => self.w.cx.update(|window, cx| {
                type_keys(window, cx, &[key, "z", "q"]);
            }),
            Do::FocusMode => {
                let ws = self.w.ws.clone();
                self.w.cx.update(|window, cx| {
                    ws.update(cx, |ws, cx| ws.toggle_focus(window, cx));
                    type_keys(window, cx, &["z", "q"]);
                });
            }
            _ => unreachable!("not an action that takes a card away"),
        }
    }
}

fn run_row(cx: &mut TestAppContext, row: &Row, at_once: bool, what: &str) {
    let mut run = Run::start_as(cx, row.has, row.size, false);
    // the note as it stands before the row: no step writes into it, and saving it just before
    // `zq` would itself ask for the frame this is here to find missing
    run.flush();
    let before = run.note();
    run.frame();
    let (last, first) = row.steps.split_last().expect("steps");
    for step in first {
        run.step(*step);
    }
    if at_once {
        run.act_and_type(*last);
    } else {
        // no long wait after it: a timer's redraw would hide one the app did not ask for
        run.step(*last);
        run.w.cx.simulate_input("zq");
    }
    run.after(row.to, &before, what);
    run.end();
}

/// Rows of the table in one test. The table is spread over tests, as the key grids are (`Part` in
/// keys_rule.rs), so the runner runs the slices side by side: one test through 56 rows, up to four
/// runs each, was the longest test of the frames file.
const ROWS_PER_TEST: usize = 8;

/// The rows of one slice of the table, with the system's reduced-motion request `reduced`.
fn table_rows(cx: &mut TestAppContext, slice: usize, reduced: bool) {
    // a press never lands on something still sliding in
    let _held = Held::new()
        .frozen(std::time::Duration::from_millis(500))
        .reduced(reduced);
    for row in TABLE.iter().skip(slice * ROWS_PER_TEST).take(ROWS_PER_TEST) {
        for at_once in [false, true] {
            if at_once && !Run::takes_a_card_away(row) {
                continue;
            }
            // Reduced motion changes only the timing of a card taken away, which the "at once"
            // runs press before any frame; a row that routes the same either way (keys_rule.rs
            // checks its places) runs once, with motion.
            if reduced && !at_once {
                continue;
            }
            let what = format!("{} (reduced {reduced}, at once {at_once})", row.what);
            run_row(cx, row, at_once, &what);
        }
    }
}

macro_rules! table_slices {
    ($($name:ident: $slice:literal,)*) => {$(
        mod $name {
            use super::*;

            #[gpui::test]
            fn with_motion(cx: &mut TestAppContext) {
                table_rows(cx, $slice, false);
            }

            #[gpui::test]
            fn with_reduced_motion(cx: &mut TestAppContext) {
                table_rows(cx, $slice, true);
            }
        }
    )*};
}

/// The table holds with only the frames the app asks for: every row, in every slice.
mod the_table_holds_with_only_the_frames_the_app_asks_for {
    use super::*;

    table_slices! {
        rows_1_to_8: 0,
        rows_9_to_16: 1,
        rows_17_to_24: 2,
        rows_25_to_32: 3,
        rows_33_to_40: 4,
        rows_41_to_48: 5,
        rows_49_to_56: 6,
    }

    /// The slices above are the whole table: a row added past the last slice fails here.
    #[test]
    fn the_slices_hold_every_row() {
        assert_eq!(
            TABLE.len().div_ceil(ROWS_PER_TEST),
            7,
            "slices of {ROWS_PER_TEST} rows"
        );
    }
}

/// The comment leaves the store while its field is open here: the text has the keys.
#[gpui::test]
fn a_comment_gone_from_the_store_while_being_edited_hands_the_keys_to_the_text(
    cx: &mut TestAppContext,
) {
    let mut run = Run::start_as(cx, Has::Yours, DESKTOP, false);
    for step in [Do::PressCard, Do::Keys("e"), Do::Type(" more"), Do::Reload] {
        run.step(step);
    }
    assert!(text_has_keys(&mut run.w));
    run.end();
}

/// Vim's Visual ends where the selection becomes a caret, so `d` does not take a character.
#[gpui::test]
fn vim_leaves_visual_when_the_keys_come_back_as_a_caret(cx: &mut TestAppContext) {
    for steps in [
        // a card shut with Esc, deleted with D, and a comment saved with Return
        &[Do::PressCard, Do::Keys("escape")][..],
        &[Do::PressCard, Do::Keys("d")],
        // ⌘⇧K is not bound under Vim: the selection bar's button sends this
        &[Do::Comment, Do::Type("again"), Do::Keys("enter")],
    ] {
        let mut run = Run::start_as(cx, Has::Yours, DESKTOP, false);
        run.w.ws.update(&mut run.w.cx, |ws, cx| ws.toggle_vim(cx));
        run.flush();
        let note = run.note();
        // words dragged over with the pointer
        run.step(Do::Select("second"));
        let ed = run
            .w
            .ws
            .read_with(&run.w.cx, |ws, _| ws.editor.clone().expect("editor"));
        ed.update(&mut run.w.cx, |e, _| e.vim_after_pointer());
        assert!(
            ed.read_with(&run.w.cx, |e, _| e.vim_in_visual()),
            "setup: Visual"
        );
        for step in steps {
            run.step(*step);
        }
        assert!(text_has_keys(&mut run.w));
        assert!(!ed.read_with(&run.w.cx, |e, _| e.vim_in_visual()));
        run.step(Do::Keys("d"));
        run.flush();
        assert_eq!(run.note(), note);
        run.w.ws.update(&mut run.w.cx, |ws, cx| ws.toggle_vim(cx));
        run.end();
    }
}

/// The phone's drawer takes the keys off a card without moving the selection in the note.
#[gpui::test]
fn the_phones_drawer_over_a_card_leaves_the_selection_as_it_was(cx: &mut TestAppContext) {
    // the sheet slides in on the real clock, which a fast test barely advances: freeze
    // every animation at a settled age, as the forced-frames table does.
    let _held = Held::new().frozen(std::time::Duration::from_millis(500));
    let mut run = Run::start_as(cx, Has::Lost, PHONE, false);
    let selection = |run: &mut Run| {
        run.w.ws.read_with(&run.w.cx, |ws, cx| {
            let ed = ws.editor.as_ref().expect("editor").read(cx);
            format!("{:?}", ed.core.sel)
        })
    };
    for step in [Do::Select("second"), Do::Pill, Do::PressCard] {
        run.step(step);
    }
    assert!(margin_has_keys(&mut run.w), "setup: the entry has the keys");
    let before = selection(&mut run);
    run.step(Do::Drawer);
    run.step(Do::Drawer);
    assert_eq!(selection(&mut run), before);
    run.end();
}

/// A field built before a theme change draws its words in the new theme's text colour.
#[gpui::test]
fn an_open_comment_field_takes_the_new_themes_text_colour(cx: &mut TestAppContext) {
    let mut run = Run::start(cx, Has::Yours, DESKTOP);
    run.step(Do::PressCard);
    run.step(Do::Keys("e"));
    let was = crate::theme::dark();
    crate::theme::set_dark(!was);
    run.w.ws.update(&mut run.w.cx, crate::settings::refresh_all);
    run.frame();
    let (drawn, text) = run.w.ws.read_with(&run.w.cx, |ws, cx| {
        let r = &ws.reader;
        (
            [r.note_field.read(cx).ink(), r.reply_field.read(cx).ink()],
            crate::theme::Theme::text(),
        )
    });
    crate::theme::set_dark(was);
    assert_eq!(drawn, [text, text]);
    run.end();
}

/// One way out of a half typed comment, new or your own: its words are kept. Each in an app of
/// its own, as a test's keys never come up again.
fn way_out(cx: &mut TestAppContext, steps: &[Do], edit: bool) {
    use Do::*;
    let has = if edit { Has::Yours } else { Has::Nothing };
    let mut run = Run::start_as(cx, has, DESKTOP, false);
    let path = run
        .w
        .ws
        .read_with(&run.w.cx, |ws, _| ws.reader.path.clone().expect("a note"));
    if edit {
        run.step(PressCard);
        run.step(Keys("e"));
        run.step(Type(" HALFTYPED"));
    } else {
        run.step(Select("second"));
        run.step(Keys("cmd-shift-k"));
        run.step(Type("HALFTYPED"));
    }
    for step in steps {
        run.step(*step);
    }
    run.flush();
    let (stored, drafted) = run.w.ws.read_with(&run.w.cx, |ws, _| {
        let bridge = ws.reader.bridge.as_ref().expect("bridge");
        let all = bridge.annotations(&path);
        let on_disk = bridge
            .note_id_at(&path)
            .and_then(|note| bridge.drafts(&note))
            .is_some_and(|d| d.values().any(|w| w.contains("HALFTYPED")));
        (
            all.iter().any(|a| a.body.contains("HALFTYPED")),
            on_disk || ws.reader.drafts.values().any(|w| w.contains("HALFTYPED")),
        )
    });
    // Return is Done: the one way out that makes the comment
    let sent = steps.iter().any(|s| matches!(s, Do::Keys("enter")));
    if edit || sent {
        assert!(stored, "the words are kept");
    } else {
        // only Done makes a new comment: before it the words are its draft
        assert!(!stored, "no comment is made without Done");
        assert!(drafted, "the words are kept as the comment's draft");
    }
    run.end();
}

macro_rules! ways_out {
    ($($name:ident: $($step:expr),+;)*) => {$(
        mod $name {
            use super::{Do::*, *};

            #[gpui::test]
            fn a_new_comment(cx: &mut TestAppContext) {
                way_out(cx, &[$($step),+], false);
            }

            #[gpui::test]
            fn your_comment(cx: &mut TestAppContext) {
                way_out(cx, &[$($step),+], true);
            }
        }
    )*};
}

/// Every way out of a half typed comment (Esc is the one that throws its words away).
mod ways {
    use super::*;

    ways_out! {
        by_return: Keys("enter");
        by_a_press_in_the_text: PressEnd;
        by_focus_mode: FocusMode;
        by_a_narrow_window: Width(NARROW);
        by_a_phones_width: Width(PHONE);
        by_the_comments_pill: Pill;
        by_the_pill_twice: Pill, Pill;
        by_cmd_backslash: Keys("cmd-\\");
        by_cmd_period: Keys("cmd-.");
        by_cmd_comma: Keys("cmd-,");
        by_cmd_n: Keys("cmd-n");
        by_cmd_p: Keys("cmd-p");
        by_cmd_k_and_esc: Keys("cmd-k"), Keys("escape");
        by_cmd_f: Keys("cmd-f");
        by_alt_bracket: Keys("alt-]");
        by_cmd_shift_k_again: Keys("cmd-shift-k");
    }
}
