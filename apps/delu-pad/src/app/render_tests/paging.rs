//! Page Up and Page Down in a note (editor/paging.rs). Which key runs which action is each
//! platform's own, checked in editor/keymap.rs; here the actions are dispatched, or the keys that
//! every platform binds alike are pressed.

use super::history_scrub::two_versions;
use super::{FrameClocks, draw, held_key_press, open_with_text, text_blocks};
use crate::app::Workspace;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::editor::keymap as k;
use crate::editor::view::Editor;
use delu_doc::model::BlockId;
use gpui::{Action, Entity, Keystroke, TestAppContext, VisualTestContext, px};

const SIZE: (f32, f32) = (1440., 900.);

/// Short paragraphs, each one line.
fn paragraphs(n: usize) -> String {
    let body: String = (1..=n)
        .map(|i| format!("Paragraph {i} has a few words in it.\n\n"))
        .collect();
    format!("# Long\n\n{body}")
}

struct Note<'a> {
    ws: Entity<Workspace>,
    ed: Entity<Editor>,
    cx: &'a mut VisualTestContext,
    blocks: Vec<BlockId>,
}

impl<'a> Note<'a> {
    /// The note open, drawn, with the keys in its page.
    fn open(cx: &'a mut TestAppContext, text: &str) -> Self {
        let (ws, cx) = open_with_text(cx, text);
        draw(cx, &ws, SIZE);
        let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
        cx.update(|window, cx| {
            let focus = ed.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        let blocks = text_blocks(&ws, cx).into_iter().map(|(id, _)| id).collect();
        Self { ws, ed, cx, blocks }
    }

    fn draw(&mut self) {
        draw(self.cx, &self.ws, SIZE);
    }

    /// The page at its top with the caret in paragraph `i`.
    fn place(&mut self, i: usize, offset: usize) {
        let block = self.blocks[i];
        self.ed.update(self.cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, offset));
            e.goal_x = None;
            e.page.scroll_to(gpui::ListOffset::default());
            cx.notify();
        });
        self.draw();
    }

    fn act(&mut self, action: impl Action) {
        self.cx.dispatch_action(action);
        self.draw();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.draw();
    }

    fn sel(&self) -> (Pos, Pos) {
        self.ed
            .read_with(self.cx, |e, _| (e.core.sel.anchor, e.core.sel.head))
    }

    fn head(&self) -> Pos {
        self.sel().1
    }

    /// Which paragraph the caret is in.
    fn paragraph(&self) -> usize {
        let block = self.head().block;
        self.blocks
            .iter()
            .position(|b| *b == block)
            .expect("the caret is in a paragraph")
    }

    fn scrolled(&self) -> f32 {
        self.ed
            .read_with(self.cx, |e, _| f32::from(e.page.scroll_top_px()))
    }

    /// The caret's place on screen.
    fn caret_y(&self) -> f32 {
        self.ed.read_with(self.cx, |e, _| {
            let h = e.core.sel.head;
            let cache = e.cache.borrow();
            let layout = cache.get(&h.block).expect("the caret's line is on screen");
            f32::from(layout.position_for(h.offset).y)
        })
    }

    fn view_height(&self) -> f32 {
        self.ed.read_with(self.cx, |e, _| {
            f32::from(e.page.viewport_bounds().size.height)
        })
    }
}

#[gpui::test]
fn page_down_moves_the_caret_a_page_in_the_same_column_and_back(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    // Typewriter mode would bring the caret's line to the middle after the page.
    crate::settings::set_typewriter(false);
    n.place(1, 10);
    let (y, start) = (n.caret_y(), n.head());

    n.act(k::MovePageDown);
    let moved = n.scrolled();
    let view = n.view_height();
    assert!(
        moved > view * 0.8 && moved < view,
        "a page less about a line: {moved} of {view}"
    );
    assert!(n.paragraph() > 8, "the caret went a page down");
    assert!(
        (n.caret_y() - y).abs() < 40.,
        "and stays where it was on screen"
    );
    assert!((9..=11).contains(&n.head().offset), "in the same column");
    assert_eq!(n.sel().0, n.head(), "with nothing selected");

    n.act(k::MovePageUp);
    assert_eq!(n.head(), start, "and back to where it was");
}

#[gpui::test]
fn shift_page_down_selects_a_page(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    n.place(1, 10);
    let start = n.head();
    n.act(k::MovePageDown);
    let a_page_on = n.head();

    n.place(1, 10);
    n.keys("shift-pagedown");
    assert_eq!(n.sel(), (start, a_page_on));
    n.keys("shift-pageup");
    assert_eq!(n.sel(), (start, start));
}

#[gpui::test]
fn scrolling_a_page_leaves_the_caret_and_typing_brings_it_back(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let mut n = Note::open(cx, &paragraphs(200));
    n.place(1, 10);
    let start = n.head();

    n.act(k::ScrollPageDown);
    n.act(k::ScrollPageDown);
    assert_eq!(n.head(), start);
    assert!(n.scrolled() > n.view_height() * 1.6, "two pages on");

    let ed = n.ed.clone();
    n.cx.update(|window, cx| {
        ed.update(cx, |e, cx| e.replace_text_in_range(None, "x", window, cx));
    });
    n.draw();
    assert!(n.scrolled() < 100., "back at the caret: {}", n.scrolled());
}

#[gpui::test]
fn the_first_and_last_pages_reach_the_very_start_and_end(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(60));
    n.place(2, 5);
    n.act(k::MovePageUp);
    assert_eq!(n.head(), Pos::new(TITLE, 0));

    let last = n.blocks[59];
    let end = n.ed.read_with(n.cx, |e, _| e.core.len_of(last));
    for _ in 0..8 {
        n.act(k::MovePageDown);
    }
    assert_eq!(n.head(), Pos::new(last, end));
    for _ in 0..8 {
        n.act(k::MovePageUp);
    }
    assert_eq!(n.head(), Pos::new(TITLE, 0));
    assert_eq!(n.scrolled(), 0.);
}

#[gpui::test]
fn a_note_shorter_than_the_page_goes_end_to_end(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(3));
    n.place(1, 5);
    n.act(k::MovePageDown);
    assert_eq!(n.paragraph(), 2);
    let len =
        n.ed.read_with(n.cx, |e, _| e.core.len_of(e.core.sel.head.block));
    assert_eq!(n.head().offset, len);
    n.act(k::MovePageUp);
    assert_eq!(n.head(), Pos::new(TITLE, 0));
}

#[gpui::test]
fn page_presses_before_a_frame_add_up(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    n.place(1, 10);
    n.keys("shift-pagedown");
    n.keys("shift-pagedown");
    let two = n.sel();

    n.place(1, 10);
    n.cx.update(|window, cx| {
        let stroke = Keystroke::parse("shift-pagedown").expect("a key");
        window.dispatch_keystroke(stroke.clone(), cx);
        window.dispatch_keystroke(stroke, cx);
    });
    n.draw();
    assert_eq!(n.sel(), two);
}

#[gpui::test]
fn a_held_page_key_pages_on_every_repeat(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(300));
    n.place(1, 10);
    for _ in 0..4 {
        n.keys("shift-pagedown");
    }
    let four = n.sel();

    n.place(1, 10);
    let stroke = Keystroke::parse("shift-pagedown").expect("a key");
    held_key_press(&n.ws, n.cx, SIZE, stroke, 3, true);
    assert_eq!(n.sel(), four);
}

#[gpui::test]
fn a_page_key_with_the_caret_scrolled_away_pages_from_the_caret(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(300));
    n.place(5, 10);
    n.act(k::MovePageDown);
    let want = n.paragraph();

    n.place(5, 10);
    for _ in 0..5 {
        n.act(k::ScrollPageDown);
    }
    n.act(k::MovePageDown);
    assert!(
        n.paragraph().abs_diff(want) <= 2,
        "a page from the caret, not from the view: {} for {want}",
        n.paragraph()
    );
}

#[gpui::test]
fn reading_mode_scrolls_a_page_with_no_caret_to_move(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    n.place(1, 10);
    let start = n.head();
    n.ed.update(n.cx, |e, cx| e.set_read_only(true, cx));
    n.draw();
    n.act(k::MovePageDown);
    assert_eq!(n.head(), start);
    assert!(n.scrolled() > n.view_height() * 0.8);
}

#[gpui::test]
fn a_code_block_taller_than_the_page_is_paged_through(cx: &mut TestAppContext) {
    let code: String = (1..=150).map(|i| format!("line {i:03}\n")).collect();
    let mut n = Note::open(
        cx,
        &format!("# Code\n\nbefore\n\n```\n{code}```\n\nafter\n"),
    );
    crate::settings::set_typewriter(false);
    let block = n.blocks[1];
    // the start of its third line: every line is 9 bytes with its break
    n.place(1, 18);
    let y = n.caret_y();
    n.act(k::MovePageDown);
    assert_eq!(n.head().block, block);
    let lines = (n.head().offset - 18) / 9;
    assert!((15..60).contains(&lines), "{lines} lines on");
    assert!((n.caret_y() - y).abs() < 40.);
    n.act(k::MovePageUp);
    assert_eq!(n.head(), Pos::new(block, 18));
}

#[gpui::test]
fn page_keys_scroll_the_note_under_the_find_box(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    n.place(1, 10);
    let start = n.head();
    n.keys("cmd-f");
    let ed = n.ed.clone();
    assert!(
        n.cx.update(|window, cx| !ed.read(cx).focus.is_focused(window)),
        "the find box has the keys"
    );
    n.act(k::ScrollPageDown);
    assert!(n.scrolled() > n.view_height() * 0.8);
    assert_eq!(n.head(), start);
}

/// The which-key card shows only after a pause on a pending key, sooner for the space leader;
/// a count alone shows none.
#[gpui::test]
fn the_which_key_card_waits_for_a_pause(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(1));
    let mut prefs = crate::settings::prefs();
    prefs.vim = true;
    crate::settings::set_prefs_for_test(prefs);
    n.ed.update(n.cx, |_, cx| cx.notify());
    n.place(0, 0);
    let mut card_after = |keys: &str, ms: u64| {
        if !keys.is_empty() {
            n.keys(keys);
        }
        n.cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        n.cx.run_until_parked();
        n.draw();
        n.cx.debug_bounds("popover:vim-which-key").is_some()
    };
    assert!(!card_after("d", 800), "typing on, one never sees it");
    assert!(card_after("", 300), "after a pause");
    assert!(!card_after("escape", 0), "gone with what waited");
    assert!(!card_after("2", 2000), "a count alone");
    assert!(!card_after("escape space", 250), "the leader's waits too");
    assert!(card_after("", 250), "but not as long");
}

#[gpui::test]
fn vim_ctrl_f_and_ctrl_b_move_a_page(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(200));
    let mut prefs = crate::settings::prefs();
    prefs.vim = true;
    crate::settings::set_prefs_for_test(prefs);
    n.ed.update(n.cx, |_, cx| cx.notify());
    n.place(1, 10);
    let start = n.head();
    n.keys("ctrl-f");
    assert!(n.paragraph() > 8, "a page down");
    n.keys("ctrl-b");
    assert_eq!(n.head(), start);
    n.keys("v ctrl-f");
    assert_eq!(n.sel().0, start, "Visual mode selects");
    assert!(n.paragraph() > 8);
}

#[gpui::test]
fn an_old_version_scrolls_a_page_while_its_drawer_has_the_keys(cx: &mut TestAppContext) {
    let old = paragraphs(200);
    let new = format!("{old}One more.\n");
    let (ws, cx, _, v1, _) = two_versions(cx, &old, &new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.preview_version(&v1, window, cx);
            window.focus(&w.focus, cx);
        });
    });
    draw(cx, &ws, SIZE);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the version is shown"));
    let top = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.page.scroll_top_px());
    let was = top(cx);
    cx.simulate_keystrokes("pagedown");
    draw(cx, &ws, SIZE);
    assert!(top(cx) > was + px(400.), "{:?} from {was:?}", top(cx));
    cx.simulate_keystrokes("pageup");
    draw(cx, &ws, SIZE);
    assert_eq!(top(cx), was);
}

/// A held Page key on a long note: a repeat lays out the page it goes to, not the note.
#[gpui::test]
fn a_page_of_a_long_note_costs_a_page(cx: &mut TestAppContext) {
    let mut n = Note::open(cx, &paragraphs(2000));
    n.place(1, 10);
    let ed = n.ed.clone();
    let rows = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.page.measured_rows());
    let before = rows(n.cx);
    let mut frames = vec![];
    for _ in 0..20 {
        // The key and the frame that scrolls, in one turn, so the frame timed is that one.
        let (cpu, _) = n.cx.update(|window, cx| {
            window.dispatch_keystroke(Keystroke::parse("shift-pagedown").expect("a key"), cx);
            let clocks = FrameClocks::start();
            window.draw(cx).clear(cx);
            clocks.elapsed()
        });
        frames.push(cpu);
        n.draw();
    }
    let measured = rows(n.cx) - before;
    assert!(n.paragraph() > 200, "twenty pages on");
    assert!(measured < 1000, "{measured} rows laid out for twenty pages");
    frames.sort();
    let median = frames[frames.len() / 2];
    eprintln!(
        "page frame on 2,000 paragraphs: median {median:?}, worst {:?}",
        frames[19]
    );
    assert!(median.as_millis() < 50, "{median:?}");
}
