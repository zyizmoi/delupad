//! A phone keyboard that answers late. It knows one line of the note and hears only afterwards
//! that the caret has gone to another, so a call may arrive for a line the writer has left. No
//! such call may write into the line that has the caret now ([`gpui::ImeSession::apply_for`]).
//!
//! [`Phone`] stands for `ImeActivity` and the Android window: a copy of the line, a queue of
//! calls, and a report back once the queue is empty.

use super::{draw, open_files, open_with_text};
use crate::app::Workspace;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::editor::view::Editor;
use crate::model::BlockId;
use gpui::{
    Bounds, ElementInputHandler, Entity, EntityInputHandler, ImeOp, ImeOutcome, ImeSession,
    TestAppContext, VisualTestContext,
};
use std::collections::{HashSet, VecDeque};

const FOUR: &str = "first line\n\nsecond line\n\nthird line\n\nfourth line\n";

struct Phone {
    ws: Entity<Workspace>,
    ed: Entity<Editor>,
    handler: ElementInputHandler<Editor>,
    session: ImeSession,
    queue: VecDeque<(i32, ImeOp)>,
    /// The line the keyboard was last told of: its number and text.
    known: (i32, String),
    /// What a random run did so far, for its failure.
    story: String,
    /// The lines its calls may change: the one it was told of, and those its own Return made.
    mine: HashSet<BlockId>,
}

fn commit(text: &str) -> ImeOp {
    ImeOp::CommitText {
        text: text.to_owned(),
        new_cursor: 1,
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

impl Phone {
    /// The note open, the caret at the end of line `line`, the keyboard told of it.
    fn on_line<'a>(
        cx: &'a mut TestAppContext,
        note: &str,
        line: usize,
    ) -> (Self, &'a mut VisualTestContext) {
        let (ws, cx) = open_with_text(cx, note);
        (Self::connect(ws, cx, line), cx)
    }

    fn connect(ws: Entity<Workspace>, cx: &mut VisualTestContext, line: usize) -> Self {
        draw(cx, &ws, (390., 844.));
        let ed = Self::editor(&ws, cx);
        ed.update_in(cx, |e, window, cx| window.focus(&e.focus, cx));
        let mut phone = Self {
            ws,
            handler: ElementInputHandler::new(Bounds::default(), ed.clone()),
            ed,
            session: ImeSession::default(),
            queue: VecDeque::new(),
            known: (0, String::new()),
            story: String::new(),
            mine: HashSet::new(),
        };
        phone.tap(cx, line, usize::MAX);
        phone.hear(cx);
        phone
    }

    /// Opens another note with the keyboard still up.
    fn open(&mut self, cx: &mut VisualTestContext, title: &str) {
        let id = self.ws.read_with(cx, |w, _| {
            let entry = w.entries.iter().find(|e| e.title == title);
            entry.map(|e| e.id.clone()).expect("the other note")
        });
        self.ws
            .update_in(cx, |w, window, cx| w.open(&id, window, cx));
        draw(cx, &self.ws, (390., 844.));
        let ed = Self::editor(&self.ws, cx);
        assert_ne!(ed, self.ed);
        ed.update_in(cx, |e, window, cx| window.focus(&e.focus, cx));
        self.handler = ElementInputHandler::new(Bounds::default(), ed.clone());
        self.ed = ed;
    }

    fn editor(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<Editor> {
        ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"))
    }

    /// Every line with its id, the title first.
    fn lines(&self, cx: &mut VisualTestContext) -> Vec<(BlockId, String)> {
        self.ed.read_with(cx, |e, _| {
            let body = e.core.units().into_iter().filter(|u| u.text);
            std::iter::once(TITLE)
                .chain(body.map(|u| u.id).filter(|id| *id != TITLE))
                .filter_map(|id| e.core.text_of(id).map(|t| (id, t.text.clone())))
                .collect()
        })
    }

    /// The lines under the title.
    fn body(&self, cx: &mut VisualTestContext) -> Vec<String> {
        let lines = self.lines(cx).into_iter().skip(1);
        lines.map(|(_, text)| text).collect()
    }

    fn caret_line(&self, cx: &mut VisualTestContext) -> BlockId {
        self.ed.read_with(cx, |e, _| e.core.sel.head.block)
    }

    /// The lines a selection over several reaches: typing replaces them.
    fn chosen_lines(
        &self,
        cx: &mut VisualTestContext,
        lines: &[(BlockId, String)],
    ) -> Vec<BlockId> {
        let sel = self.ed.read_with(cx, |e, _| e.core.sel);
        let at = |block: BlockId| lines.iter().position(|(id, _)| *id == block);
        match (at(sel.anchor.block), at(sel.head.block)) {
            (Some(a), Some(h)) if a != h => lines[a.min(h)..=a.max(h)]
                .iter()
                .map(|(id, _)| *id)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The writer's finger: the caret goes to a line (0 is the title), and the keyboard does not
    /// know yet.
    fn tap(&mut self, cx: &mut VisualTestContext, line: usize, at: usize) {
        let (block, text) = self.lines(cx)[line].clone();
        let at = (0..=text.len())
            .rev()
            .find(|i| *i <= at && text.is_char_boundary(*i))
            .unwrap_or(0);
        self.ed.update(cx, |e, _| {
            e.core.break_coalescing();
            e.core.sel = Selection::caret(Pos::new(block, at));
        });
    }

    /// Chooses from the start of one line to the end of another.
    fn choose(&mut self, cx: &mut VisualTestContext, from: usize, to: usize) {
        let lines = self.lines(cx);
        let (first, last) = (&lines[from], &lines[to]);
        self.ed.update(cx, |e, _| {
            e.core.sel = Selection {
                anchor: Pos::new(first.0, 0),
                head: Pos::new(last.0, last.1.len()),
            };
        });
    }

    /// The keyboard makes a call, for the line it knows.
    fn call(&mut self, op: ImeOp) {
        self.queue.push_back((self.known.0, op));
    }

    /// One call arrives. Only the keyboard's own lines may change.
    fn answer(&mut self, cx: &mut VisualTestContext) -> Option<ImeOutcome> {
        let (made_for, op) = self.queue.pop_front()?;
        let before = self.lines(cx);
        let said = format!("{op:?}");
        let mut may = self.mine.clone();
        may.extend(self.chosen_lines(cx, &before));
        let outcome = cx.update(|window, cx| {
            self.session
                .apply_for(&mut self.handler, None, made_for, op, window, cx)
        });
        let own_key = outcome == ImeOutcome::Backspace && self.mine.contains(&self.caret_line(cx));
        if outcome == ImeOutcome::Backspace {
            // The key joins the line to the one before it.
            let here = self.caret_line(cx);
            may.extend(
                before
                    .windows(2)
                    .filter(|pair| pair[1].0 == here && self.mine.contains(&here))
                    .map(|pair| pair[0].0),
            );
            cx.simulate_keystrokes("backspace");
            cx.update(|window, cx| {
                self.session.look(&mut self.handler, None, true, window, cx);
            });
        }
        let after = self.lines(cx);
        for line in &before {
            assert!(
                may.contains(&line.0) || after.contains(line),
                "{said} for line {made_for} changed another: {before:?} to {after:?}; {}",
                self.story
            );
        }
        if outcome != ImeOutcome::Dropped {
            let here = self.caret_line(cx);
            let made = !before.iter().any(|(id, _)| *id == here);
            // The keyboard's own Backspace on an empty first line takes the line away, and the
            // caret goes to the next one.
            if made || own_key || may.contains(&here) {
                self.mine.insert(here);
            }
        }
        Some(outcome)
    }

    /// All calls arrive, then the keyboard is told what the line with the caret holds.
    fn hear(&mut self, cx: &mut VisualTestContext) {
        while self.answer(cx).is_some() {}
        let told = cx.update(|window, cx| {
            self.session
                .look(&mut self.handler, None, false, window, cx);
            self.ed.update(cx, |e, cx| {
                let s = e.selected_text_range(true, window, cx)?;
                let text = e.text_for_range(0..usize::MAX, &mut None, window, cx)?;
                Some((text, s.range, s.reversed))
            })
        });
        if let Some((text, chosen, reversed)) = told {
            let chosen = if reversed {
                chosen.end..chosen.start
            } else {
                chosen
            };
            self.session.told(&text, chosen);
            let now = (self.session.number(), text);
            if now != self.known {
                self.known = now;
                self.session.reset();
                self.ed
                    .update_in(cx, |e, window, cx| e.unmark_text(window, cx));
            }
            self.mine = HashSet::from([self.caret_line(cx)]);
        }
    }

    /// Gboard's own Undo, as recorded on a Pixel 7: the line it knows becomes `text`.
    fn undo_of_its_own(&mut self, text: &str) {
        let end = units(&self.known.1);
        for op in [
            ImeOp::FinishComposing,
            ImeOp::SetSelection { start: 0, end },
            ImeOp::ReplaceText {
                start: 0,
                end,
                text: text.to_owned(),
                new_cursor: 1,
            },
            ImeOp::SetSelection { start: 0, end: 0 },
            ImeOp::FinishComposing,
            commit(""),
            ImeOp::FinishComposing,
        ] {
            self.call(op);
        }
    }
}

/// Lines two to four cut, then the keyboard's own undo of what it saw on line two: it wrote
/// that over the first line, and saved it.
#[gpui::test]
fn an_undo_made_before_a_cut_was_told_leaves_the_first_line(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 2);
    phone.choose(cx, 2, 4);
    cx.simulate_keystrokes("cmd-x");
    phone.tap(cx, 1, usize::MAX);
    let cut = phone.body(cx);
    phone.undo_of_its_own("second line");
    phone.hear(cx);
    assert_eq!(phone.body(cx), cut);
    assert_eq!(cut[0], "first line");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(
        phone.body(cx),
        ["first line", "second line", "third line", "fourth line"],
        "the app's own undo brings the cut lines back"
    );
}

#[gpui::test]
fn letters_and_deletes_for_a_line_the_caret_has_left_are_dropped(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 2);
    phone.call(commit("a"));
    phone.call(ImeOp::DeleteSurrounding {
        before: 3,
        after: 0,
    });
    phone.tap(cx, 4, usize::MAX);
    phone.hear(cx);
    let opened = ["first line", "second line", "third line", "fourth line"];
    assert_eq!(phone.body(cx), opened);
    // The keyboard has heard: it types on in the line with the caret.
    phone.call(commit("!"));
    phone.hear(cx);
    assert_eq!(phone.body(cx)[3], "fourth line!");
}

/// Return and the letters after it are typed faster than the app answers: they belong to the
/// line the Return made.
#[gpui::test]
fn letters_typed_right_after_return_land_on_the_new_line(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 2);
    for typed in ["\n", "n", "e", "w", "\n", "x"] {
        phone.call(commit(typed));
    }
    phone.hear(cx);
    assert_eq!(
        phone.body(cx),
        [
            "first line",
            "second line",
            "new",
            "x",
            "third line",
            "fourth line"
        ]
    );
}

/// A word being composed is one field's from its first letter to its last.
#[gpui::test]
fn a_line_keeps_its_number_while_it_is_written(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 2);
    let number = phone.session.number();
    for so_far in ["n", "ne", "new"] {
        phone.call(ImeOp::SetComposingText {
            text: so_far.to_owned(),
            new_cursor: 1,
        });
        phone.hear(cx);
    }
    phone.call(commit("new"));
    phone.hear(cx);
    assert_eq!(phone.session.number(), number);
    phone.tap(cx, 3, 0);
    phone.hear(cx);
    assert_ne!(
        phone.session.number(),
        number,
        "another line, another field"
    );
}

/// How many steps the app's own Undo has.
fn steps_to_undo(phone: &Phone, cx: &mut VisualTestContext) -> usize {
    let mut core = phone.ed.read_with(cx, |e, _| e.core.clone());
    std::iter::from_fn(|| core.undo().then_some(())).count()
}

/// The keyboard's own undo of a move from `from` to `to`, once it has heard of the move: a fresh
/// call for the line with the caret. Nothing may change, and typing goes on where it was.
#[track_caller]
fn refused(phone: &mut Phone, cx: &mut VisualTestContext, text: &str) {
    let (before, steps) = (phone.lines(cx), steps_to_undo(phone, cx));
    let caret = phone.ed.read_with(cx, |e, _| e.core.sel);
    phone.undo_of_its_own(text);
    let outcomes: Vec<_> = std::iter::from_fn(|| phone.answer(cx)).collect();
    assert!(outcomes.contains(&ImeOutcome::Refused), "{outcomes:?}");
    assert_eq!(outcomes.last(), Some(&ImeOutcome::Dropped));
    assert_eq!(phone.lines(cx), before);
    assert_eq!(
        steps_to_undo(phone, cx),
        steps,
        "no step for the app's own Undo"
    );
    assert_eq!(phone.ed.read_with(cx, |e, _| e.core.sel), caret);
    phone.hear(cx);
}

/// Open a note, tap its last line, press Gboard's Undo: it wrote the first line there.
#[gpui::test]
fn the_keyboards_undo_of_a_move_between_lines_changes_nothing(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 1);
    phone.tap(cx, 2, usize::MAX);
    phone.hear(cx);
    phone.tap(cx, 4, usize::MAX);
    phone.hear(cx);
    refused(&mut phone, cx, "second line");
    // Pressed again, it goes one line further back.
    refused(&mut phone, cx, "first line");
    // A word chosen in the line is not the line.
    let line = phone.caret_line(cx);
    phone.ed.update(cx, |e, _| {
        e.core.sel = Selection {
            anchor: Pos::new(line, 0),
            head: Pos::new(line, "fourth".len()),
        };
    });
    phone.hear(cx);
    refused(&mut phone, cx, "first line");
    phone.tap(cx, 4, usize::MAX);
    phone.hear(cx);
    phone.call(commit("!"));
    phone.hear(cx);
    assert_eq!(
        phone.body(cx),
        ["first line", "second line", "third line", "fourth line!"]
    );
}

/// The keyboard stays up while another note opens, and its history with it.
#[gpui::test]
fn the_keyboards_undo_brings_no_line_of_one_note_into_another(cx: &mut TestAppContext) {
    let note = |name: &str, body: &str| (name.to_owned(), format!("{body}\n"));
    let (ws, cx) = open_files(
        cx,
        &[
            note("Parking", "first line\n\nsecond line"),
            note("Newsletter", "short rides\n\nlong rides"),
        ],
    );
    let mut phone = Phone::connect(ws, cx, 1);
    let first = phone.body(cx);
    let other = if first[0] == "first line" {
        "Newsletter"
    } else {
        "Parking"
    };
    phone.open(cx, other);
    phone.tap(cx, 2, usize::MAX);
    phone.hear(cx);
    refused(&mut phone, cx, &first[0]);
}

/// A title written over would rename the file and rewrite the links to it.
#[gpui::test]
fn the_keyboards_undo_moves_no_text_between_the_title_and_a_line(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, FOUR, 1);
    let title = phone.lines(cx)[0].1.clone();
    assert!(!title.is_empty());
    phone.tap(cx, 0, usize::MAX);
    phone.hear(cx);
    refused(&mut phone, cx, "first line");
    phone.tap(cx, 3, usize::MAX);
    phone.hear(cx);
    refused(&mut phone, cx, &title);
}

/// What the rule must let through: a suggestion for a line's only word, a line that says the
/// same already, a line the writer has chosen, and the line's own earlier text.
#[gpui::test]
fn the_keyboard_still_replaces_a_whole_line_when_it_is_asked_to(cx: &mut TestAppContext) {
    fn replace(phone: &mut Phone, cx: &mut VisualTestContext, text: &str) -> Option<ImeOutcome> {
        phone.call(ImeOp::ReplaceText {
            start: 0,
            end: units(&phone.known.1),
            text: text.to_owned(),
            new_cursor: 1,
        });
        let outcome = phone.answer(cx);
        phone.hear(cx);
        outcome
    }
    let note = "milk\n\nmilk\n\nteh\n\nbread\n";
    let (mut phone, cx) = Phone::on_line(cx, note, 1);
    let applied = Some(ImeOutcome::Applied);
    phone.tap(cx, 2, usize::MAX);
    phone.hear(cx);
    assert_eq!(replace(&mut phone, cx, "milk"), applied, "the same already");
    phone.tap(cx, 3, usize::MAX);
    phone.hear(cx);
    assert_eq!(replace(&mut phone, cx, "the"), applied, "a suggestion");
    phone.tap(cx, 4, usize::MAX);
    phone.hear(cx);
    phone.choose(cx, 4, 4);
    phone.hear(cx);
    assert_eq!(replace(&mut phone, cx, "milk"), applied, "a chosen line");
    phone.tap(cx, 3, usize::MAX);
    phone.hear(cx);
    phone.call(commit("se"));
    phone.hear(cx);
    assert_eq!(phone.body(cx), ["milk", "milk", "these", "milk"]);
    assert_eq!(
        replace(&mut phone, cx, "the"),
        applied,
        "its own earlier text"
    );
    assert_eq!(phone.body(cx), ["milk", "milk", "the", "milk"]);
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Cut, type, delete, undo and redo across lines while the keyboard lags behind. No line but the
/// keyboard's own ever changes ([`Phone::answer`]); undoing it all gives the note as opened, and
/// redoing it all the last text.
#[gpui::test]
fn random_edits_with_a_late_keyboard_undo_to_the_opened_note(cx: &mut TestAppContext) {
    for seed in 1..=40u64 {
        let (mut phone, cx) = Phone::on_line(cx, FOUR, 1);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let opened = phone.lines(cx);
        phone.story = format!("seed {seed}:");
        for _ in 0..40 {
            let count = phone.lines(cx).len();
            let step = rng.below(13);
            phone.story.push_str(&format!(" {step}"));
            match step {
                0..=2 => phone.call(commit(["a", "b ", "\u{4f60}"][step])),
                3 => {
                    for text in ["q", "qu"] {
                        phone.call(ImeOp::SetComposingText {
                            text: text.to_owned(),
                            new_cursor: 1,
                        });
                    }
                    phone.call(commit("quo"));
                }
                4 => phone.call(ImeOp::DeleteSurrounding {
                    before: 1 + rng.below(3),
                    after: 0,
                }),
                5 => phone.call(commit("\n")),
                6 => phone.tap(cx, 1 + rng.below(count - 1), rng.below(12)),
                7 => {
                    // The writer sees the note before choosing lines in it.
                    phone.hear(cx);
                    let last = phone.lines(cx).len() - 1;
                    let from = 1 + rng.below(last);
                    phone.choose(cx, from, last.min(from + rng.below(3)));
                    cx.simulate_keystrokes("cmd-x");
                }
                8 => cx.simulate_keystrokes("cmd-z"),
                9 => cx.simulate_keystrokes("cmd-shift-z"),
                10 => {
                    phone.answer(cx);
                }
                11 => {
                    let (_, text) = phone.lines(cx)[rng.below(count)].clone();
                    phone.undo_of_its_own(&text);
                }
                _ => phone.hear(cx),
            }
        }
        phone.hear(cx);
        let last = phone.lines(cx);
        let texts = |lines: &[(BlockId, String)]| -> Vec<String> {
            lines.iter().map(|(_, text)| text.clone()).collect()
        };
        let mut undone = 0;
        while phone.ed.read_with(cx, |e, _| e.core.can_undo()) {
            cx.simulate_keystrokes("cmd-z");
            undone += 1;
        }
        assert_eq!(texts(&phone.lines(cx)), texts(&opened), "{}", phone.story);
        for _ in 0..undone {
            cx.simulate_keystrokes("cmd-shift-z");
        }
        assert_eq!(texts(&phone.lines(cx)), texts(&last), "{}", phone.story);
    }
}

/// `ImeActivity`'s rule for a report: whether it starts the keyboard's connection over. Android
/// takes nothing from the connection it replaces, so a key on its way there is lost.
fn restarts(held: i32, phone: &Phone) -> bool {
    held < phone.session.oldest()
}

impl Phone {
    /// The keyboard sends `op`, and `next` before it has heard what the editor made of it.
    #[track_caller]
    fn and_at_once(&mut self, cx: &mut VisualTestContext, op: ImeOp, next: &str) {
        let held = self.known.0;
        self.call(op);
        self.hear(cx);
        assert!(!restarts(held, self), "the key after it is lost");
        self.queue.push_back((held, commit(next)));
        self.hear(cx);
    }
}

/// A shortcut that rewrites the line, and Return, which moves to another one, leave the keyboard
/// connected: the next letter arrives.
#[gpui::test]
fn a_letter_right_after_the_keyboards_own_change_of_text_arrives(cx: &mut TestAppContext) {
    let (mut phone, cx) = Phone::on_line(cx, "see\n", 1);
    for letter in [" ", "[", "[", "I", "n", "k", "]"] {
        phone.call(commit(letter));
        phone.hear(cx);
    }
    phone.and_at_once(cx, commit("]"), "a");
    assert_eq!(phone.body(cx), ["see Inka"]);
    phone.and_at_once(cx, commit("\n"), "b");
    assert_eq!(phone.body(cx), ["see Inka", "b"]);
    // the writer's finger on another line is not the keyboard's doing: it starts over
    let held = phone.known.0;
    phone.tap(cx, 1, 0);
    phone.hear(cx);
    assert!(restarts(held, &phone));
}
