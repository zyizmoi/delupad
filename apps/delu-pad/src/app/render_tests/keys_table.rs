//! The table of internal-notes/KEYS-OWNER.md: after each change, where the next letters go.
//! Real keys and presses; the note's file is compared byte for byte.

use super::super::ai::pump_sync;
use super::super::{draw, open_files, select_words};
use super::*;

const NARROW: (f32, f32) = (900., 900.);

/// What stands in the margin when the row starts.
#[derive(Clone, Copy)]
enum Has {
    Nothing,
    Yours,
    Delus,
    Lost,
}

/// One thing the person, or the world, does.
#[derive(Clone, Copy)]
enum Do {
    /// Words selected in the note.
    Select(&'static str),
    /// A press past the last word of the second paragraph.
    PressEnd,
    /// A press on the card or the Detached entry.
    PressCard,
    Press(&'static str),
    Keys(&'static str),
    Type(&'static str),
    Pill,
    FocusMode,
    Width((f32, f32)),
    OtherWindowDeletes,
    OtherWindowFairPoint,
    /// The reply field opened on the card, as its "Argue back" does.
    Reply,
    /// The phone's library drawer, opened or shut.
    Drawer,
    /// A comment on the selected words, as the selection bar asks for one.
    Comment,
    Reload,
    /// The next frame leaves every card out, whatever the reason.
    LeftOut,
}

/// Where `zq` goes.
#[derive(Clone, Copy)]
enum To {
    /// Into the note right after these words.
    Note(&'static str),
    /// Into the note in place of these words: they are still selected.
    Instead(&'static str),
    /// Nowhere in the note or a field: the card that shows chips has them.
    Card,
    /// The comment's field, which then reads this.
    Comment(&'static str),
    Reply(&'static str),
}

struct Row {
    what: &'static str,
    has: Has,
    size: (f32, f32),
    steps: &'static [Do],
    to: To,
}

macro_rules! rows {
    ($($what:literal, $has:ident, $size:ident, [$($step:expr),*] => $to:expr;)*) => {{
        use Do::*;
        &[$(Row { what: $what, has: Has::$has, size: $size, steps: &[$($step),*], to: $to }),*]
    }};
}

const SECOND: To = To::Note("A second");
const END: To = To::Note("to type in.");

const TABLE: &[Row] = rows![
    "a press in the text", Yours, DESKTOP, [PressCard, PressEnd] => END;
    "a press on a card", Yours, DESKTOP, [PressCard] => To::Card;
    "the same press again", Yours, DESKTOP, [Select("second"), PressCard, PressCard] => SECOND;
    "Esc on a card", Yours, DESKTOP, [Select("second"), PressCard, Keys("escape")] => SECOND;
    "a press on a Detached entry", Lost, DESKTOP, [PressCard] => To::Card;
    "Esc on an entry", Lost, DESKTOP, [Select("second"), PressCard, Keys("escape")] => SECOND;
    "⌥] to a card", Delus, DESKTOP, [Keys("alt-]")] => To::Card;
    "⌥] in focus mode", Delus, DESKTOP, [PressEnd, FocusMode, Keys("alt-]")] => END;
    "⌥] in a narrow window", Delus, NARROW, [Select("second"), Keys("alt-]")] => SECOND;
    "the comments pill", Yours, DESKTOP, [PressEnd, Pill] => END;
    "⌘K and Esc over a card", Yours, DESKTOP,
        [Select("second"), PressCard, Keys("cmd-k"), Keys("escape")] => To::Instead("second");
    "⌘K and Esc over an entry", Lost, DESKTOP,
        [Select("second"), PressCard, Keys("cmd-k"), Keys("escape")] => To::Instead("second");
    "⌘K and Esc from the comment field", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab"), Keys("cmd-k"), Keys("escape")] => SECOND;
    "narrow: a glyph", Yours, NARROW, [PressEnd, Press("glyph-hit")] => END;
    "narrow: a press on the card in the flow", Yours, NARROW,
        [PressEnd, Press("glyph-hit"), Press("inflow-card")] => END;
    "phone: a glyph", Yours, PHONE, [PressEnd, Press("glyph-hit")] => END;
    "phone: a press on the sheet", Delus, PHONE,
        [PressEnd, Press("glyph-hit"), Press("touch-sheet")] => END;
    "phone: the sheet with only the list", Lost, PHONE, [PressEnd, Pill] => END;
    "phone: an entry in that sheet", Lost, PHONE, [Pill, PressCard] => To::Card;
    "phone: that sheet shut under the entry", Lost, PHONE,
        [Select("second"), Pill, PressCard, Press("sheet-close")] => SECOND;
    "closing the Detached list", Lost, DESKTOP,
        [Select("second"), PressCard, Press("detached-head")] => SECOND;
    "⌘⇧K on words", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k")] => To::Comment("zq");
    "⌘⇧K in focus mode", Nothing, DESKTOP,
        [FocusMode, Select("second"), Keys("cmd-shift-k")] => To::Comment("zq");
    "⌘⇧K in a narrow window", Nothing, NARROW,
        [Select("second"), Keys("cmd-shift-k")] => To::Comment("zq");
    "⌘⇧K on a phone", Nothing, PHONE,
        [Select("second"), Keys("cmd-shift-k")] => To::Comment("zq");
    "⌘⇧K on your comment's words", Yours, DESKTOP,
        [Select("quota"), Keys("cmd-shift-k")] => To::Comment("my own wordszq");
    "⌘⇧K on your comment's words in focus mode", Yours, DESKTOP,
        [FocusMode, Select("quota"), Keys("cmd-shift-k")] => To::Comment("my own wordszq");
    "Return in the comment field", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab"), Keys("enter")] => SECOND;
    "Esc in the comment field", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Keys("escape")] => SECOND;
    "a press in the text while writing", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab"), PressEnd] => END;
    "R", Delus, DESKTOP, [PressCard, Keys("r")] => To::Reply("zq");
    "Esc in the reply field", Delus, DESKTOP, [PressCard, Keys("r"), Keys("escape")] => To::Card;
    "D on your comment", Yours, DESKTOP, [Select("second"), PressCard, Keys("d")] => SECOND;
    "D on an entry", Lost, DESKTOP, [Select("second"), PressCard, Keys("d")] => SECOND;
    "Fair point", Delus, DESKTOP, [Select("second"), PressCard, Keys("a")] => SECOND;
    "Dismiss", Delus, DESKTOP, [Select("second"), PressCard, Keys("d")] => SECOND;
    "D on an entry in the phone's sheet", Lost, PHONE,
        [Pill, PressCard, Keys("d")] => To::Note("this parking ");
    "Esc in focus mode over a reply", Delus, DESKTOP,
        [PressEnd, PressCard, Keys("r"), FocusMode, Keys("escape")] => END;
    "another window deletes Delu's card", Delus, DESKTOP,
        [Select("second"), PressCard, OtherWindowDeletes] => SECOND;
    "another window deletes the card being replied to", Delus, DESKTOP,
        [PressEnd, PressCard, Keys("r"), Type("ab"), OtherWindowDeletes] => END;
    "a reload without the card being replied to", Delus, DESKTOP,
        [PressEnd, PressCard, Keys("r"), Type("ab"), Reload] => END;
    "Fair point elsewhere while replying", Delus, DESKTOP,
        [PressCard, Keys("r"), Type("ab "), OtherWindowFairPoint] => To::Reply("ab zq");
    "Fair point elsewhere while replying, narrow", Delus, NARROW,
        [PressEnd, Press("glyph-hit"), Reply, Type("ab "), OtherWindowFairPoint] => To::Reply("ab zq");
    "Fair point elsewhere while replying, phone", Delus, PHONE,
        [PressEnd, Press("glyph-hit"), Reply, Type("ab "), OtherWindowFairPoint] => To::Reply("ab zq");
    "the Delete button", Yours, DESKTOP,
        [Select("second"), PressCard, Press("own-delete")] => SECOND;
    "another window deletes it", Yours, DESKTOP,
        [Select("second"), PressCard, OtherWindowDeletes] => SECOND;
    "a reload without it", Yours, DESKTOP, [Select("second"), PressCard, Reload] => SECOND;
    "a card left out of the frame", Delus, DESKTOP,
        [Select("second"), PressCard, LeftOut] => SECOND;
    "focus mode over a card", Yours, DESKTOP, [Select("second"), PressCard, FocusMode] => SECOND;
    "focus mode over a half-typed comment", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab "), FocusMode] => To::Comment("ab zq");
    "focus mode over a half-typed reply", Delus, DESKTOP,
        [PressCard, Keys("r"), Type("ab "), FocusMode] => To::Reply("ab zq");
    "leaving focus mode while writing", Nothing, DESKTOP,
        [FocusMode, Select("second"), Keys("cmd-shift-k"), Type("ab "), FocusMode]
        => To::Comment("ab zq");
    "a narrow window over a card", Yours, DESKTOP,
        [Select("second"), PressCard, Width(NARROW)] => SECOND;
    "a narrow window over a half-typed comment", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab "), Width(NARROW)]
        => To::Comment("ab zq");
    "a phone's width over a half-typed comment", Nothing, DESKTOP,
        [Select("second"), Keys("cmd-shift-k"), Type("ab "), Width(PHONE)] => SECOND;
    "another window deletes the comment being edited", Yours, DESKTOP,
        [Select("second"), PressCard, Keys("e"), Type(" more"), OtherWindowDeletes] => SECOND;
];

struct Run {
    w: Win,
    other: Option<Win>,
    size: (f32, f32),
    /// Every step is followed by two forced frames. Without this, by only the frames the app
    /// asks for itself (`frames::asked`).
    forced: bool,
    /// The size the window was last given, for the runs that force nothing.
    sized: (f32, f32),
}

#[path = "keys_frames.rs"]
mod frames;

#[path = "field_kept.rs"]
mod kept_open;

impl Run {
    fn start(cx: &mut TestAppContext, has: Has, size: (f32, f32)) -> Self {
        Self::start_as(cx, has, size, true)
    }

    fn start_as(cx: &mut TestAppContext, has: Has, size: (f32, f32), forced: bool) -> Self {
        let mut w = match has {
            Has::Yours => open(cx, Kind::Yours),
            Has::Delus => open(cx, Kind::Delus),
            Has::Lost => open(cx, Kind::Detached),
            Has::Nothing => {
                let (ws, cx) = open_files(cx, &[("Parking".to_owned(), NOTE.to_owned())]);
                ws.update(cx, |w, _| w.reader.window_active = true);
                draw(cx, &ws, DESKTOP);
                let dir = cx.update(|_, cx| cx.global::<SharedStore>().top_dirs()[0].clone());
                Win {
                    ws,
                    cx: cx.clone(),
                    dir,
                    id: String::new(),
                }
            }
        };
        // the setup's own keys come up: held, a row's ⌘⇧K would read as their repeat
        for key in ["cmd-shift-k", "enter", "backspace"] {
            let keystroke = gpui::Keystroke::parse(key).expect("a key");
            w.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        if size == PHONE {
            w.cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
        }
        let mut run = Self {
            w,
            other: None,
            size,
            forced,
            sized: DESKTOP,
        };
        run.frame();
        run
    }

    fn frame(&mut self) {
        if self.forced {
            draw(&mut self.w.cx, &self.w.ws, self.size);
            draw(&mut self.w.cx, &self.w.ws, self.size);
        } else {
            if self.sized != self.size {
                self.sized = self.size;
                self.w
                    .cx
                    .simulate_resize(gpui::size(px(self.size.0), px(self.size.1)));
            }
            frames::asked(&mut self.w.cx);
        }
    }

    /// Past the double click's time, so each press is a single click; drawn again, so it lands on
    /// what is there now.
    fn wait(&mut self) {
        self.w
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_secs(1));
        self.w.cx.run_until_parked();
        self.frame();
    }

    fn press_at(&mut self, at: Point<Pixels>) {
        self.w.cx.simulate_click(at, Modifiers::none());
        self.w.cx.run_until_parked();
    }

    fn press(&mut self, name: &str) {
        self.wait();
        let b = self
            .w
            .cx
            .debug_bounds(selector(name.to_owned()))
            .unwrap_or_else(|| panic!("{name} is drawn"));
        // the sheet and the card in the flow: their left edge, away from the buttons
        let at = match name {
            "touch-sheet" | "inflow-card" => point(b.left() + px(8.), b.center().y),
            _ => b.center(),
        };
        self.press_at(at);
    }

    fn step(&mut self, step: Do) {
        match step {
            Do::PressEnd => {
                self.wait();
                let at = elsewhere(&mut self.w);
                self.press_at(at);
            }
            Do::PressCard => {
                let id = self.w.id.clone();
                let entry = format!("detached-item-{id}");
                let name = if drawn(&mut self.w, &entry) {
                    entry
                } else {
                    format!("mn-card-{id}")
                };
                self.press(&name);
            }
            Do::Press(name) => self.press(name),
            _ => self.other_step(step),
        }
        self.w.cx.run_until_parked();
        self.frame();
    }

    fn other_step(&mut self, step: Do) {
        let w = &mut self.w;
        match step {
            Do::PressEnd | Do::PressCard | Do::Press(_) => unreachable!("done by `step`"),
            Do::Select(words) => select_words(&w.ws, &mut w.cx, words),
            Do::Keys(keys) => {
                w.cx.simulate_keystrokes(keys);
                // and up again, or a later ⌘⇧K reads as the repeat of a ⌘K still held
                for key in keys.split(' ') {
                    let keystroke = gpui::Keystroke::parse(key).expect("a key");
                    w.cx.simulate_event(gpui::KeyUpEvent { keystroke });
                }
            }
            Do::Comment => w.cx.update(|window, cx| {
                window.dispatch_action(Box::new(crate::delu_reader::MarginNote), cx)
            }),
            Do::Drawer => {
                w.cx.update(|window, cx| w.ws.update(cx, |ws, cx| ws.toggle_drawer(window, cx)))
            }
            Do::Type(words) => w.cx.simulate_input(words),
            Do::Pill => {
                w.cx.update(|window, cx| {
                    w.ws.update(cx, |ws, cx| ws.reader_toggle_notes(window, cx))
                });
            }
            Do::FocusMode => {
                w.cx.update(|window, cx| w.ws.update(cx, |ws, cx| ws.toggle_focus(window, cx)));
            }
            Do::Width(size) => self.size = size,
            Do::OtherWindowDeletes => {
                let other = self.other.get_or_insert_with(|| second(w));
                let id = w.id.clone();
                other
                    .ws
                    .update(&mut other.cx, |ws, cx| ws.reader_delete(&id, cx));
            }
            Do::OtherWindowFairPoint => {
                let other = self.other.get_or_insert_with(|| second(w));
                let id = w.id.clone();
                other.ws.update(&mut other.cx, |ws, cx| {
                    ws.reader_act(&id, Action::Accept, cx)
                });
            }
            Do::Reply => {
                let id = w.id.clone();
                w.cx.update(|window, cx| {
                    w.ws.update(cx, |ws, cx| ws.reader_begin_reply(&id, window, cx))
                });
            }
            Do::Reload => {
                let id = w.id.clone();
                w.ws.update(&mut w.cx, |ws, cx| {
                    let path = ws.reader.path.clone().expect("a note");
                    let bridge = ws.reader.bridge.as_mut().expect("bridge");
                    bridge
                        .remove(&path, &delu_annot::AnnotationId::new(id.as_str()))
                        .expect("removed");
                    ws.reader_refresh(cx);
                });
            }
            Do::LeftOut => w.ws.update(&mut w.cx, leave_every_card_out),
        }
    }

    /// The note's file from its title on: the header above it holds the note's id.
    fn note(&mut self) -> String {
        let all = String::from_utf8(file(&mut self.w)).expect("utf-8");
        all[all.find("# Parking").expect("the title")..].to_owned()
    }

    fn flush(&mut self) {
        self.w.ws.update(&mut self.w.cx, |ws, cx| {
            assert!(ws.flush(cx), "saved {:?}", ws.reader.comment_failed)
        });
        pump_sync(&mut self.w.cx);
    }

    fn check(&mut self, to: To, what: &str) {
        // the note as it stands, saved
        if matches!(to, To::Note(_) | To::Instead(_)) {
            self.flush();
        }
        let before = self.note();
        self.w.cx.simulate_input("zq");
        self.after(to, &before, what);
    }

    /// `zq` has been typed: where did it go.
    fn after(&mut self, to: To, before: &str, what: &str) {
        self.w.cx.run_until_parked();
        self.frame();
        let (comment, reply) = self.w.ws.read_with(&self.w.cx, |ws, cx| {
            (
                ws.reader.note_field.read(cx).text.to_string(),
                ws.reader.reply_field.read(cx).text.to_string(),
            )
        });
        let expected = match to {
            To::Note(after) => {
                self.flush();
                assert!(before.contains(after), "{what}: {before}");
                before.replacen(after, &format!("{after}zq"), 1)
            }
            To::Instead(words) => {
                self.flush();
                assert!(before.contains(words), "{what}: {before}");
                before.replacen(words, "zq", 1)
            }
            To::Card => {
                assert!(
                    margin_has_keys(&mut self.w),
                    "{what}: the card has the keys"
                );
                assert!(!comment.contains("zq") && !reply.contains("zq"), "{what}");
                before.to_owned()
            }
            To::Comment(reads) => {
                assert_eq!(comment, reads, "{what}: the comment field");
                before.to_owned()
            }
            To::Reply(reads) => {
                assert_eq!(reply, reads, "{what}: the reply field");
                before.to_owned()
            }
        };
        assert_eq!(self.note(), expected, "{what}: the note's file");
    }

    fn end(mut self) {
        if self.size == PHONE {
            self.w
                .cx
                .update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
        }
        if let Some(mut other) = self.other.take() {
            other.cx.update(|window, _| window.remove_window());
        }
        self.w.cx.update(|window, _| window.remove_window());
    }
}

/// What [`Do::LeftOut`] does.
fn leave_every_card_out(ws: &mut Workspace, cx: &mut gpui::Context<Workspace>) {
    ws.reader.cards.clear();
    let margin = ws.reader.margin.clone().expect("the margin");
    margin.update(cx, |_, cx| cx.notify());
}

#[gpui::test]
fn after_every_change_the_next_letters_go_where_the_table_says(cx: &mut TestAppContext) {
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    for row in TABLE {
        let mut run = Run::start(cx, row.has, row.size);
        for step in row.steps {
            run.step(*step);
        }
        run.check(row.to, row.what);
        run.end();
    }
    crate::design::motion::freeze(None);
}

fn stored(run: &mut Run) -> Vec<(State, String)> {
    let w = &mut run.w;
    w.ws.read_with(&w.cx, |ws, _| {
        let path = ws.reader.path.clone().expect("a note");
        let bridge = ws.reader.bridge.as_ref().expect("bridge");
        let all = bridge.annotations(&path);
        all.into_iter().map(|a| (a.state, a.body)).collect()
    })
}

/// The review's R2-1: a comment typed in focus mode, or half typed when it is switched on, stays
/// in its field and leaves the selected words alone.
#[gpui::test]
fn focus_mode_never_takes_the_words_a_comment_is_being_written_on(cx: &mut TestAppContext) {
    for mid_typing in [false, true] {
        let mut run = Run::start(cx, Has::Nothing, DESKTOP);
        if !mid_typing {
            run.step(Do::FocusMode);
        }
        run.step(Do::Select("second paragraph"));
        run.step(Do::Keys("cmd-shift-k"));
        run.step(Do::Type("too "));
        if mid_typing {
            run.step(Do::FocusMode);
        }
        run.step(Do::Type("vague"));
        run.step(Do::Keys("enter"));
        run.flush();
        let before = run.note();
        assert!(
            before.contains("A second paragraph to type in."),
            "{before}"
        );
        assert_eq!(stored(&mut run), [(State::Open, "too vague".to_owned())]);
        // the selection is a caret at its end now
        run.check(To::Note("A second paragraph"), "after Return");
        run.end();
    }
}

/// The review's R2-2: closing the Detached list lets the picked entry go, so no letter is lost
/// and `d` deletes nothing.
#[gpui::test]
fn closing_the_detached_list_leaves_no_keys_on_the_hidden_entry(cx: &mut TestAppContext) {
    let mut run = Run::start(cx, Has::Lost, DESKTOP);
    run.step(Do::PressEnd);
    run.step(Do::PressCard);
    let kept = stored(&mut run);
    run.step(Do::Press("detached-head"));
    run.step(Do::Type("hello"));
    run.step(Do::Keys("d"));
    run.flush();
    assert!(run.note().contains("to type in.hellod"), "{}", run.note());
    assert_eq!(stored(&mut run), kept);
    run.end();
}

/// The words a card stands on are removed outside the app: its `d` is the note's letter.
#[gpui::test]
fn a_change_outside_the_app_leaves_no_keys_on_a_card_not_drawn(cx: &mut TestAppContext) {
    for has in [Has::Yours, Has::Delus] {
        let mut run = Run::start(cx, has, DESKTOP);
        run.step(Do::PressEnd);
        run.step(Do::PressCard);
        run.flush();
        let path = run.w.dir.join("Parking.md");
        let disk = std::fs::read_to_string(&path).expect("read");
        let line = "Everyone always loves this parking quota and nobody disagrees with it at all.";
        std::fs::write(&path, disk.replace(line, "Gone.")).expect("written");
        run.w
            .ws
            .update(&mut run.w.cx, |ws, cx| ws.refresh_external(None, cx));
        pump_sync(&mut run.w.cx);
        run.frame();
        let name = format!("mn-card-{}", run.w.id);
        let shown = drawn(&mut run.w, &name);
        assert_eq!(
            margin_has_keys(&mut run.w),
            shown,
            "keys only on a drawn card"
        );
        assert_eq!(text_has_keys(&mut run.w), !shown, "else the text has them");
        run.end();
    }
}

#[gpui::test]
fn fair_point_in_one_window_closes_the_card_in_the_other_and_its_d_is_a_letter(
    cx: &mut TestAppContext,
) {
    let mut run = Run::start(cx, Has::Delus, DESKTOP);
    let mut other = second(&mut run.w);
    run.step(Do::PressEnd);
    run.step(Do::PressCard);
    assert!(margin_has_keys(&mut run.w), "setup: the card has the keys");
    let id = run.w.id.clone();
    other.ws.update(&mut other.cx, |ws, cx| {
        ws.reader_act(&id, Action::Accept, cx)
    });
    other.cx.run_until_parked();
    run.frame();
    let here = run.w.ws.read_with(&run.w.cx, |ws, _| {
        ws.reader.cards.iter().find(|c| c.id == id).map(|c| c.state)
    });
    assert_eq!(here, Some(State::Accepted), "taken in by this window");
    run.w.cx.simulate_input("d");
    run.w.cx.run_until_parked();
    assert_eq!(comment(&mut run.w).map(|c| c.0), Some(State::Accepted));
    run.flush();
    assert!(run.note().contains("to type in.d"), "{}", run.note());
    other.cx.update(|window, _| window.remove_window());
    run.end();
}

/// Deleted in another window while its field is open here: the half typed words go into the
/// comment, so Undo brings them back.
#[gpui::test]
fn a_comment_deleted_elsewhere_keeps_the_words_being_written(cx: &mut TestAppContext) {
    let mut run = Run::start(cx, Has::Yours, DESKTOP);
    run.step(Do::PressCard);
    run.step(Do::Keys("e"));
    run.step(Do::Type(" more"));
    run.step(Do::OtherWindowDeletes);
    assert_eq!(
        comment(&mut run.w),
        Some((State::Dismissed, "my own words more".to_owned()))
    );
    assert!(text_has_keys(&mut run.w));
    run.end();
}
