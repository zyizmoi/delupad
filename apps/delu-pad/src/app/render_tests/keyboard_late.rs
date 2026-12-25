//! A phone keyboard that answers late. It knows one line of the note and hears only afterwards
//! that the caret has gone to another, so a call may arrive for a line the writer has left. No
//! such call may write into the line that has the caret now ([`gpui::ImeSession::apply_for`]).
//!
//! [`Phone`] stands for `ImeActivity` and the Android window: a copy of the line, a queue of
//! calls, and a report back once the queue is empty.

use super::{draw, open_with_text};
use crate::app::Workspace;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::editor::view::Editor;
use crate::model::BlockId;
use gpui::{
    Bounds, ElementInputHandler, Entity, EntityInputHandler, ImeOp, ImeOutcome, ImeSession,
    TestAppContext, VisualTestContext,
};
use std::collections::{HashSet, VecDeque};

const FOUR: &str = "# N\n\nfirst line\n\nsecond line\n\nthird line\n\nfourth line\n";

struct Phone {
    ed: Entity<Editor>,
    handler: ElementInputHandler<Editor>,
    session: ImeSession,
    queue: VecDeque<(i32, ImeOp)>,
    /// The line the keyboard was last told of: its number and text.
    known: (i32, String),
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
        draw(cx, &ws, (390., 844.));
        let ed = Self::editor(&ws, cx);
        ed.update_in(cx, |e, window, cx| window.focus(&e.focus, cx));
        let mut phone = Self {
            handler: ElementInputHandler::new(Bounds::default(), ed.clone()),
            ed,
            session: ImeSession::default(),
            queue: VecDeque::new(),
            known: (0, String::new()),
            mine: HashSet::new(),
        };
        phone.tap(cx, line, usize::MAX);
        phone.hear(cx);
        (phone, cx)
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
                "{said} for line {made_for} changed another: {before:?} to {after:?}"
            );
        }
        if outcome != ImeOutcome::Dropped {
            let here = self.caret_line(cx);
            let made = !before.iter().any(|(id, _)| *id == here);
            if made || may.contains(&here) {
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
                e.selected_text_range(true, window, cx)?;
                e.text_for_range(0..usize::MAX, &mut None, window, cx)
            })
        });
        if let Some(text) = told {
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
        let mut steps = Vec::new();
        for _ in 0..40 {
            let count = phone.lines(cx).len();
            let step = rng.below(12);
            steps.push(step);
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
        assert_eq!(
            texts(&phone.lines(cx)),
            texts(&opened),
            "seed {seed}: {steps:?}"
        );
        for _ in 0..undone {
            cx.simulate_keystrokes("cmd-shift-z");
        }
        assert_eq!(
            texts(&phone.lines(cx)),
            texts(&last),
            "seed {seed}: {steps:?}"
        );
    }
}
