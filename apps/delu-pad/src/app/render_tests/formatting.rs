//! Callouts, the link picker, the selection bar, highlight and Note.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    QA71_TALENT, block_with_text, body_text, caret_point, draw, note_place, open_files,
    open_library, open_with_note, open_with_text, painted_frame_until, phone_touch, quotes_of,
    select_across, select_text, select_words, shape_of, text_blocks,
};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

/// A new callout keeps the writer's last colours but not a remembered glyph:
/// the pear `!` is the default, a picked emoji stays with its callout.
#[gpui::test]
fn new_callouts_keep_the_last_colour_but_not_the_last_emoji(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_note(cx);
    let kind = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .new_callout_kind()
        })
    };
    crate::editor::emoji::save_callout(None, None, Some("💡"));
    assert_eq!(
        kind(&ws, cx),
        BlockKind::Callout {
            emoji: "!".into(),
            bg: None,
            border: None,
            text_color: None,
            md: Some("note".into()),
        },
        "plain, with the pear glyph"
    );
    crate::editor::emoji::save_callout(Some("light-blue"), Some("blue"), None);
    assert_eq!(
        kind(&ws, cx),
        BlockKind::Callout {
            emoji: "!".into(),
            bg: Some(crate::model::ColorName("light-blue".into())),
            border: Some(crate::model::ColorName("blue".into())),
            text_color: None,
            md: Some("note".into()),
        },
        "the last colours are kept"
    );
    crate::editor::emoji::save_callout(None, None, None);
}

/// Typing `[[` opens the link picker, Enter makes a wiki chip, and Esc leaves
/// the raw text; the phone toolbar's `[[` key takes the same path.
#[gpui::test]
fn typing_double_bracket_opens_the_link_picker(cx: &mut TestAppContext) {
    use crate::editor::links::MentionKind;
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_library(cx, &["Ideas", "Parking"]);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&parking, window, cx)));
    draw(cx, &ws, (1360., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let caret = |ed: &Entity<crate::editor::view::Editor>, cx: &mut VisualTestContext| {
        ed.update(cx, |e, cx| {
            let b = e.core.units()[1].id;
            let end = e.core.len_of(b);
            e.core.sel = Selection::caret(Pos::new(b, end));
            cx.notify();
        });
        cx.update(|window, cx| window.focus(&ed.read(cx).focus.clone(), cx));
    };
    caret(&ed, cx);
    cx.simulate_input("[[");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.mention
                .as_ref()
                .is_some_and(|m| m.kind == MentionKind::Wiki),
            "the picker is open"
        );
    });
    cx.simulate_keystrokes("enter");
    let (text, link) = ed.read_with(cx, |e, _| {
        let t = e.core.text_of(e.core.units()[1].id).expect("text");
        (
            t.text.clone(),
            t.spans()
                .find_map(|(_, m)| m.link.clone())
                .expect("the link mark"),
        )
    });
    assert!(text.ends_with("Ideas"), "{text}");
    assert_eq!(link, "delu-wiki:Ideas", "the writer's mark");

    // Esc leaves the raw query, and the next parse can chipify it.
    caret(&ed, cx);
    cx.simulate_input("[[Park");
    cx.simulate_keystrokes("escape");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.mention.is_none(), "Esc closed the picker");
        let t = e.core.text_of(e.core.units()[1].id).expect("text");
        assert!(t.text.ends_with("[[Park"), "{}", t.text);
    });
}

/// Typing `@` opens the same picker and Enter writes the same wikilink
/// mark as `[[` (one write path); "Link to a note" over a selection wraps
/// the selected words as the label, and the slash item opens the picker.
#[gpui::test]
fn at_sign_and_link_to_a_note_write_one_wikilink(cx: &mut TestAppContext) {
    use crate::editor::links::MentionKind;
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_library(cx, &["Ideas", "Parking"]);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&parking, window, cx)));
    draw(cx, &ws, (1360., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let body = |ed: &Entity<crate::editor::view::Editor>, cx: &mut VisualTestContext| {
        ed.update(cx, |e, _| e.core.units()[1].id)
    };
    let mark = |ed: &Entity<crate::editor::view::Editor>, cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            e.core
                .text_of(e.core.units()[1].id)
                .expect("text")
                .spans()
                .find_map(|(_, m)| m.link.clone())
                .expect("the link mark")
        })
    };
    // `@` then Enter: the converged wikilink write path.
    let b = body(&ed, cx);
    ed.update(cx, |e, cx| {
        let end = e.core.len_of(b);
        e.core.sel = Selection::caret(Pos::new(b, end));
        cx.notify();
    });
    cx.update(|window, cx| window.focus(&ed.read(cx).focus.clone(), cx));
    cx.simulate_input("@");
    ws.read_with(cx, |w, cx| {
        assert!(
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .mention
                .as_ref()
                .is_some_and(|m| m.kind == MentionKind::At),
            "@ opens the picker"
        );
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(mark(&ed, cx), "delu-wiki:Ideas", "the @ pick is a wikilink");
    // "Link to a note" over a selection wraps the words as the label:
    // the first three letters of the note's own first sentence.
    ed.update(cx, |e, cx| {
        e.core.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(b, 3),
        };
        cx.notify();
    });
    cx.update(|window, cx| {
        let ed = ed.clone();
        ed.update(cx, |e, cx| e.open_note_link(window, cx));
    });
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let m = e.mention.clone();
        assert_eq!(
            m.as_ref().and_then(|m| m.label.as_deref()),
            Some("Par"),
            "the picker carries the selected words as its label (mention: {m:?})"
        );
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(
        mark(&ed, cx),
        "delu-wiki:Ideas|Par",
        "the selected words stay as the link text"
    );
    // The slash item opens the same picker at the caret.
    cx.update(|window, cx| {
        let ed = ed.clone();
        ed.update(cx, |e, cx| {
            e.run_slash(crate::editor::menus::SlashKind::NoteLink, window, cx)
        });
    });
    ws.read_with(cx, |w, cx| {
        assert!(
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .mention
                .as_ref()
                .is_some_and(|m| m.kind == MentionKind::At),
            "the slash item opens the picker"
        );
    });
}

/// The selection bar's primary row is Highlight · Note · Copy · Aa; the format
/// group (marks, turn-into) shows only while Aa is open, fits at 1000, closes
/// when the selection collapses or changes block, and a click on the top bar
/// puts the bar away while the selection stays.
#[gpui::test]
fn the_selection_bar_starts_with_highlight_and_note(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n\nA second sentence follows here.\n",
    );
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let hl = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight on the bar");
    let note = cx.debug_bounds("tb-note").expect("Note on the bar");
    assert!(
        hl.origin.x < note.origin.x,
        "Highlight, then Note: {hl:?} {note:?}"
    );
    let copy = cx.debug_bounds("tb-copy").expect("Copy on the bar");
    assert!(note.origin.x < copy.origin.x, "then Copy: {copy:?}");
    let text = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        hl.left() >= text.left() && hl.left() >= px(348.),
        "the bar starts in the text column at 1440: {hl:?} vs {text:?}"
    );
    // No format keys while Aa is closed; Aa reveals them, again closes them.
    assert!(
        cx.debug_bounds("tb-b").is_none(),
        "no bold while Aa is closed"
    );
    assert!(
        cx.debug_bounds("tb-turn").is_none(),
        "no turn-into while Aa is closed"
    );
    let aa = cx.debug_bounds("tb-format").expect("Aa on the bar");
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("tb-b").is_some(), "Aa reveals the marks");
    assert!(cx.debug_bounds("tb-turn").is_some(), "Aa reveals turn-into");
    assert!(
        cx.debug_bounds("tb-highlight").is_some(),
        "the primary row stays while Aa is open"
    );
    let aa = cx.debug_bounds("tb-format").expect("Aa stays on the bar");
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("tb-b").is_none(),
        "a second Aa closes the group"
    );
    draw(cx, &ws, (1000., 900.));
    let hl = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight fits at 1000");
    let text = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        hl.left() >= text.left() && hl.right() <= px(1000.),
        "the bar stays in the column and the pane at 1000: {hl:?} vs {text:?}"
    );
    // Aa closes when the selection collapses, and when it moves to another block.
    let aa = cx.debug_bounds("tb-format").expect("Aa at 1000");
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(cx.debug_bounds("tb-b").is_some(), "Aa open again");
    select_words(&ws, cx, "second sentence");
    draw(cx, &ws, (1000., 900.));
    assert!(cx.debug_bounds("tb-b").is_none(), "a new block closes Aa");
    let aa = cx.debug_bounds("tb-format").expect("Aa still on the bar");
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        cx.debug_bounds("tb-b").is_some(),
        "Aa opens on the new block"
    );
    ws.update(cx, |w, cx| {
        use delu_doc::editor::core::{Pos, Selection};
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            let (id, _) = e
                .core
                .doc
                .blocks
                .iter()
                .find_map(|b| b.text.text.find("second sentence").map(|i| (b.id, i)))
                .expect("the second block");
            e.core.sel = Selection::caret(Pos::new(id, 0));
            cx.notify();
        });
    });
    draw(cx, &ws, (1000., 900.));
    select_words(&ws, cx, "second sentence");
    draw(cx, &ws, (1000., 900.));
    assert!(
        cx.debug_bounds("tb-b").is_none(),
        "collapsing the selection closes Aa"
    );
    // A press on the top bar hides the bar; the words stay selected.
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1000., 900.));
    let before = ws.read_with(cx, note_place);
    cx.simulate_click(point(px(500.), px(6.)), Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        cx.debug_bounds("tb-highlight").is_none(),
        "the bar went with the click"
    );
    assert_eq!(ws.read_with(cx, note_place), before);
}

/// At 390 the desktop toolbar is replaced by the touch bar; it is still 8 px inside the viewport.
#[gpui::test]
fn the_touch_selection_bar_stays_inside_the_viewport(cx: &mut TestAppContext) {
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (390., 844.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (390., 844.));
    let bar = cx
        .debug_bounds("selection-bar")
        .expect("the touch selection bar");
    assert!(
        bar.left() >= px(8.) && bar.right() <= px(382.),
        "the touch bar stays 8 px inside the screen: {bar:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The words' block and byte range, for scroll placement in the selection-bar tests.
fn word_range(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    words: &str,
) -> (delu_doc::model::BlockId, usize) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let mut at = None;
        e.core.doc.for_each_block(|b| {
            if let Some(i) = b.text.text.find(words) {
                at = Some((b.id, i));
            }
        });
        at.expect("the words are in a block")
    })
}

/// Scrolls the page so the caret at (`block`, `offset`) sits `gap` px below `top`.
fn scroll_caret_to(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
    top: gpui::Pixels,
    gap: f32,
) {
    let y = f32::from(caret_point(ws, cx, block, offset).y);
    let delta = y - f32::from(top) - gap;
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(delta));
            cx.notify();
        });
    });
}

/// Forty paragraphs, each holding a numbered marker word: enough that the page
/// scrolls at phone and desktop heights alike.
fn many_paragraphs() -> String {
    let mut s = String::from("# Rumour\n\n");
    for n in 1..=40 {
        s.push_str(&format!("Point {n} is a rumour nobody checked.\n\n"));
    }
    s
}

/// Scrolls down in steps until `block` has been laid out (its caret can be measured).
fn scroll_until_laid_out(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) {
    for _ in 0..40 {
        let laid = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .cache
                .borrow()
                .get(&block)
                .is_some()
        });
        if laid {
            return;
        }
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.page.scroll_by(px(300.));
                cx.notify();
            });
        });
        draw(cx, ws, size);
    }
    panic!("the paragraph was never laid out");
}

/// The selection bar must never cover the top bar: with the selected line just
/// under it, the bar flips below the selection (1440, desktop bar).
#[gpui::test]
fn the_selection_bar_flips_below_a_first_line_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &many_paragraphs());
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "Point 30");
    draw(cx, &ws, (1440., 900.));
    let (block, off) = word_range(&ws, cx, "Point 30");
    scroll_until_laid_out(&ws, cx, block, (1440., 900.));
    let top_bar = cx.debug_bounds("top-bar").expect("the top bar");
    // Mid-viewport the bar sits above the line; a scroll carries it with the line.
    scroll_caret_to(&ws, cx, block, off, top_bar.bottom(), 300.);
    draw(cx, &ws, (1440., 900.));
    let before = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight on the bar");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(120.));
            cx.notify();
        });
    });
    draw(cx, &ws, (1440., 900.));
    let after = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight after the scroll");
    let moved = f32::from(before.origin.y - after.origin.y);
    assert!(
        (moved - 120.).abs() <= 6.,
        "the bar follows the scroll by the scrolled amount: before={before:?} after={after:?}"
    );
    assert!(
        !after.intersects(&top_bar),
        "after a scroll the bar still clears the top bar: bar={after:?} top={top_bar:?}"
    );
    // With the selected line just under the top bar, the bar flips below it.
    scroll_caret_to(&ws, cx, block, off, top_bar.bottom(), 4.);
    draw(cx, &ws, (1440., 900.));
    let line_y = caret_point(&ws, cx, block, off).y;
    let hl = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight on the flipped bar");
    assert!(
        !hl.intersects(&top_bar),
        "the bar must not cover the top bar: bar={hl:?} top={top_bar:?} line_y={line_y:?}"
    );
    assert!(
        hl.origin.y >= line_y + px(20.),
        "the bar flips below the first line under the top bar: bar={hl:?} line_y={line_y:?}"
    );
}

/// The same at 390 on the touch bar, with the keyboard up: a selection taller
/// than the space between the top bar and the keyboard pins inside that space,
/// near the caret's edge, covering neither.
#[gpui::test]
fn the_phone_selection_bar_never_covers_chrome_at_the_top_or_keyboard(cx: &mut TestAppContext) {
    crate::delu_mobile::set_keyboard(320.);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &many_paragraphs());
    draw(cx, &ws, (390., 844.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    // One short selection in the first line under the top bar: the bar flips below.
    select_words(&ws, cx, "Point 30");
    draw(cx, &ws, (390., 844.));
    let (block, off) = word_range(&ws, cx, "Point 30");
    scroll_until_laid_out(&ws, cx, block, (390., 844.));
    let top_bar = cx.debug_bounds("top-bar").expect("the phone top bar");
    scroll_caret_to(&ws, cx, block, off, top_bar.bottom(), 30.);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let line_y = caret_point(&ws, cx, block, off).y;
    let bar = cx
        .debug_bounds("selection-bar")
        .expect("the touch selection bar");
    assert!(
        !bar.intersects(&top_bar),
        "the bar must not cover the phone top bar: bar={bar:?} top={top_bar:?} line_y={line_y:?}"
    );
    assert!(
        bar.origin.y >= line_y + px(20.),
        "the bar flips below the first line: bar={bar:?} line_y={line_y:?}"
    );
    assert!(
        bar.bottom() <= px(844. - 320.),
        "the bar stays above the keyboard: {bar:?}"
    );
    assert!(
        bar.left() >= px(8.) && bar.right() <= px(382.),
        "the bar stays inside the editor column: {bar:?}"
    );
    // A selection taller than the view between chrome and keyboard: neither side
    // fits, so the bar pins inside, near the caret (head) edge at the bottom.
    crate::delu_mobile::set_keyboard(400.);
    let (last, last_at) = word_range(&ws, cx, "Point 34");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = delu_doc::editor::core::Selection {
                anchor: delu_doc::editor::core::Pos::new(block, 0),
                head: delu_doc::editor::core::Pos::new(last, last_at + "Point 34".len()),
            };
            cx.notify();
        });
    });
    scroll_caret_to(&ws, cx, block, 0, top_bar.bottom(), 4.);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let bar = cx
        .debug_bounds("selection-bar")
        .expect("the bar for a tall selection");
    assert!(
        !bar.intersects(&top_bar) && bar.bottom() <= px(844. - 400. - 8.),
        "a tall selection pins the bar between chrome and keyboard: bar={bar:?} top={top_bar:?}"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The annotations of one kind on the open note, as their stored quotes.
/// The words each comment not yet sent is on.
fn drafts_on(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .filter(|c| c.is_draft())
            .map(|c| c.quote.clone())
            .collect()
    })
}

fn quotes_of_kind(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    kind: delu_annot::Kind,
) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        w.reader
            .bridge
            .as_ref()
            .expect("bridge")
            .annotations(&path)
            .into_iter()
            .filter(|a| a.kind == kind)
            .map(|a| a.anchor.exact)
            .collect()
    })
}

/// The block and bytes of `words` in the editor, for the paint probe.
fn block_range_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    words: &str,
) -> (u64, std::ops::Range<usize>) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none()
                && let Some(i) = b.text.text.find(words)
            {
                found = Some((b.id.0, i..i + words.len()));
            }
        });
        found.expect("the words are in a block")
    })
}

/// Both doors to Highlight — a real press on the bar and ⌘⇧Y — must put a fill over the
/// selection, and a second press on the same words takes it off. The spec's R12a–c.
#[gpui::test]
fn the_highlight_button_and_key_both_highlight_the_selection(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let focus_editor = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let ed = ws.read(cx).editor.clone().expect("the note");
            window.focus(&ed.read(cx).focus.clone(), cx);
        });
    };
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let at = cx
        .debug_bounds("tb-highlight")
        .expect("the bar's Highlight key")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota".to_owned()],
        "a press on the bar highlights the selection"
    );
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.reader.error(),
            None,
            "the action has nothing to complain of"
        )
    });
    let (block, range) = block_range_of(&ws, cx, "parking quota");
    crate::editor::text::deco_probe::start();
    draw(cx, &ws, (1440., 900.));
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .any(|(id, k, r, _, _)| *id == block && *k == "mark" && *r == range),
        "the fill is painted on the selected glyphs: {deco:?}"
    );

    // The same words on the key take the highlight back off.
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        quotes_of_kind(&ws, cx, Kind::Highlight).is_empty(),
        "a second press toggles it off"
    );

    // And the key on its own adds it, with the same clean error surface.
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota".to_owned()],
        "⌘⇧Y highlights the selection"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// A selection that overlaps a highlight only adds the words that were not already covered.
/// `plan_highlight` has always known this; the writer used to skip every sliced portion.
#[gpui::test]
fn highlighting_a_selection_that_overlaps_a_highlight_adds_the_gaps(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota"]
    );

    select_words(&ws, cx, "quota from");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let mut quotes = quotes_of_kind(&ws, cx, Kind::Highlight);
    quotes.sort();
    assert_eq!(
        quotes,
        vec!["from".to_owned(), "parking quota".to_owned()],
        "only the uncovered words are added"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// A highlighted paragraph does not join the title, where the highlight could not follow: the
/// view tells the engine where the marked words are.
#[gpui::test]
fn a_highlighted_line_does_not_join_the_title(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(cx, "Cities copy the same parking quota.\n");
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    ed.update(cx, |e, _| {
        let title = e.core.doc.title.text.clone();
        e.core.sel = Selection::caret(Pos::new(TITLE, title.len()));
        e.core.delete_forward();
        assert_eq!(e.core.doc.title.text, title);
        assert!(e.core.doc.plain_text().contains("parking quota"));
    });
}

/// The editor's selection is plain text; the mirror holds Markdown. An anchor written from
/// inline marks must quote what reads, not the syntax characters around it.
#[gpui::test]
fn a_selection_that_reads_plain_gets_a_plain_anchor(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same *parking quota* from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota from");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota from".to_owned()],
        "the anchor quotes the words as they read"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// F6's decision gate: the writer anchors on the exact words selected in the editor, first glyph
/// included. The pass-1 browser's "atters for" mark was stale data, not what this code writes.
#[gpui::test]
fn a_reader_highlight_anchors_on_the_words_selected(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(cx, QA71_TALENT);
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "matters for");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["matters for".to_owned()],
        "the anchor quotes exactly the selected words"
    );
    let (block, range) = block_range_of(&ws, cx, "matters for");
    let (painted, glyphs) =
        painted_frame_until(&ws, cx, "the highlight fill", |painted, glyphs| {
            painted
                .iter()
                .any(|(id, kind, r, _, _)| *id == block && *kind == "mark" && *r == range)
                && glyphs
                    .iter()
                    .any(|(id, ix, _)| *id == block && *ix == range.start)
        });
    let mark = painted
        .iter()
        .find(|(id, kind, r, _, _)| *id == block && *kind == "mark" && *r == range)
        .expect("the fill over the selected words");
    let first = glyphs
        .iter()
        .find(|(id, ix, _)| *id == block && *ix == range.start)
        .expect("the first selected glyph");
    assert!(
        (mark.3.left() - first.2.left()).abs() <= px(0.5),
        "the fill starts on the first glyph: {:?} vs {:?}",
        mark.3,
        first.2
    );
}

/// Note goes through the same two doors and the same error surface as Highlight (owner's F1
/// scope): the bar and ⌘⇧K each add one margin note on the selection.
#[gpui::test]
fn the_note_button_and_key_both_add_a_margin_note(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let at = cx
        .debug_bounds("tb-note")
        .expect("the bar's Note key")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        drafts_on(&ws, cx),
        vec!["parking quota".to_owned()],
        "a press on the bar starts the note on those words"
    );
    assert!(
        quotes_of_kind(&ws, cx, Kind::Comment).is_empty(),
        "and it is no comment until Done"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
    ws.update(cx, |w, cx| w.reader_note_cancel(cx));

    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        drafts_on(&ws, cx),
        vec!["parking quota".to_owned()],
        "⌘⇧K starts the note after the first was cancelled"
    );
    assert!(quotes_of_kind(&ws, cx, Kind::Comment).is_empty());
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// F11 (desktop audit): a margin note on a selection spanning several paragraphs must not
/// silently anchor to one block. It refuses with a reason the writer can act on, and makes
/// no note at all (one empty note per paragraph would litter the margin).
#[gpui::test]
fn a_margin_note_on_a_multi_paragraph_selection_refuses_with_a_reason(cx: &mut TestAppContext) {
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nFirst paragraph about quotas and permits.\n\nSecond paragraph about the lottery.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    assert!(
        blocks.len() >= 2,
        "two paragraphs to select across: {blocks:?}"
    );
    select_across(&ws, cx, (blocks[0].0, 0), (blocks[1].0, blocks[1].1));
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_margin_note(window, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        quotes_of_kind(&ws, cx, delu_annot::Kind::Comment),
        Vec::<String>::new(),
        "no margin note is anchored to part of a multi-paragraph selection"
    );
    ws.read_with(cx, |w, _| {
        let why = w.reader.error().expect("the refusal says why");
        assert!(
            why.contains("one passage"),
            "the reason names the one-passage rule: {why:?}"
        );
    });
}

/// A new note starts with the caret in its title (audit #53): the title is
/// where a writer names the note, and its 38 px line is not a block heading.
#[gpui::test]
fn a_new_note_starts_in_the_title(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.new_doc(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the new note is open");
        let e = ed.read(cx);
        assert_eq!(
            e.core.sel.head.block,
            delu_doc::editor::core::TITLE,
            "the caret is in the title"
        );
    });
}

/// A chip is one inline box: even at a wrap point its words stay on one row and carry one fill
/// (`design/mockup.html`'s `white-space: nowrap`). The desktop and phone widths both get a chip
/// that starts near a row's end.
#[gpui::test]
fn a_wikilink_chip_never_breaks_across_rows(cx: &mut TestAppContext) {
    for (size, words) in [((1440., 900.), 20), ((390., 844.), 9)] {
        let text = format!(
            "# N\n\n{}[[A thought about umbrellas]] and some more words to finish it.\n",
            "word ".repeat(words)
        );
        let (ws, cx) = open_with_text(cx, &text);
        draw(cx, &ws, size);
        let (painted, glyphs) = painted_frame_until(&ws, cx, "the wiki chip", |painted, _| {
            painted
                .iter()
                .filter(|(_, kind, ..)| *kind == "wiki")
                .count()
                == 1
        });
        let wiki: Vec<_> = painted
            .iter()
            .filter(|(_, kind, ..)| *kind == "wiki")
            .collect();
        assert_eq!(wiki.len(), 1, "one chip fill at {size:?}: {wiki:?}");
        let top = wiki[0].3.top();
        assert!(
            wiki.iter().all(|(_, _, _, at, _)| at.top() == top),
            "the chip stays on one row at {size:?}: {wiki:?}"
        );
        let block = wiki[0].0;
        let span = wiki[0].2.clone();
        let on_row: Vec<_> = glyphs
            .iter()
            .filter(|(b, i, g)| *b == block && span.contains(i) && g.top() > top)
            .collect();
        assert!(
            on_row.iter().all(|(_, _, g)| g.top() == on_row[0].2.top()),
            "every chip glyph is on the chip's row at {size:?}"
        );
    }
}

/// Android QA: dragging the first word of a two-word highlight leaves the second
/// word highlighted where it stayed, and one undo restores the whole highlight.
#[gpui::test]
fn dragging_part_of_a_highlight_leaves_the_rest_and_undo_restores_it(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let note = "# N\n\nsample libra four\n\nsix seven eight\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "sample libra");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    let before_quotes = quotes_of(&ws, cx);
    let before_shape = ws.read_with(cx, |w, _| shape_of(w));
    assert_eq!(before_shape.0, 1, "one highlight before the move");
    assert!(
        before_quotes
            .iter()
            .any(|(_, q)| q.trim() == "sample libra"),
        "the highlight covers both words: {before_quotes:?}"
    );

    let source = block_with_text(&ws, cx, "sample libra");
    let target = block_with_text(&ws, cx, "six seven");
    let at = body_text(&ws, cx, source)
        .find("sample")
        .expect("the moved word");
    select_text(&ws, cx, source, at, at + "sample".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let slot = body_text(&ws, cx, target)
        .find("six")
        .expect("the target word");
    let aim = caret_point(&ws, cx, target, slot) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, target).contains("sample"),
        "the run landed in the target: {:?}",
        body_text(&ws, cx, target)
    );
    let after = quotes_of(&ws, cx);
    assert!(
        after.iter().any(|(_, q)| q.trim() == "libra"),
        "the word that stayed keeps its highlight: {after:?}"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| shape_of(w)).2,
        0,
        "no annotation detaches"
    );

    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, _| {
            assert!(e.core.undo(), "the move is one undo step")
        });
    });
    ws.update_in(cx, |w, window, cx| w.reader_changed(window, cx));
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, source),
        "sample libra four",
        "undo restores the source text"
    );
    assert_eq!(
        quotes_of(&ws, cx),
        before_quotes,
        "undo restores the whole highlight"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| shape_of(w)),
        before_shape,
        "undo restores every annotation"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The mirror's copy of the open note.
fn mirror_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.as_deref().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("bridge");
        bridge.note_text(path).expect("the mirror holds the note")
    })
}

/// A drop that took no comment along leaves the mirror for the typing pause.
#[gpui::test]
fn a_word_drop_with_no_comment_syncs_after_the_pause(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\nsample libra four\n\nsix seven eight\n");
    draw(cx, &ws, (1440., 900.));
    let source = block_with_text(&ws, cx, "sample libra");
    let target = block_with_text(&ws, cx, "six seven");
    select_text(&ws, cx, source, 0, "sample".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let aim = caret_point(&ws, cx, target, "six ".len()) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(body_text(&ws, cx, target).contains("sample"));
    assert!(
        mirror_of(&ws, cx).contains("sample libra four"),
        "nothing synced in the drop's frame"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(360));
    cx.run_until_parked();
    assert!(!mirror_of(&ws, cx).contains("sample libra four"));
    motion::set_test_level(None);
}

/// Words that stand twice, each time with a comment: one is dragged, the other stays.
const TWICE: &str =
    "# N\n\nsample the rent four\n\nsix seven eight\n\nThe last line has the rent too.\n";

/// `TWICE` with both its comments drawn, and their ids: the dragged one first.
fn open_twice(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext, [String; 2]) {
    let (ws, cx) = open_with_text(cx, TWICE);
    draw(cx, &ws, (1440., 900.));
    let ids = cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            let path = w.reader.path.clone().expect("a note is open");
            let bridge = w.reader.bridge.as_mut().expect("bridge");
            let ids =
                [("sample ", " four"), ("The last line has ", " too.")].map(|(before, after)| {
                    bridge
                        .annotate_user(
                            &path,
                            delu_annot::Kind::Comment,
                            "the rent",
                            before,
                            after,
                            "c",
                        )
                        .expect("the comment")
                        .to_string()
                });
            w.reader_refresh(cx);
            ids
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    (ws, cx, ids)
}

/// Drags the first paragraph's "the rent" to before "seven".
fn drag_the_rent(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let source = block_with_text(ws, cx, "sample the rent");
    let target = block_with_text(ws, cx, "six seven");
    let at = body_text(ws, cx, source)
        .find("the rent")
        .expect("the moved words");
    select_text(ws, cx, source, at, at + "the rent".len());
    draw(cx, ws, (1440., 900.));
    let press = caret_point(ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let slot = body_text(ws, cx, target)
        .find("seven")
        .expect("the target word");
    let aim = caret_point(ws, cx, target, slot) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(mirror_of(ws, cx).contains("six the rent"), "the drop");
}

/// That comment `id` is on "the rent" between these words.
fn assert_on(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: &str,
    (before, after): (&str, &str),
) {
    let found = ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("bridge");
        bridge.annotations(&path)
    });
    let a = found
        .iter()
        .find(|a| a.id.as_str() == id)
        .expect("the comment");
    assert_eq!(a.anchor.exact, "the rent", "{a:?}");
    assert!(
        a.anchor.prefix.ends_with(before) && a.anchor.suffix.starts_with(after),
        "after {before:?}, before {after:?}: {a:?}"
    );
}

/// An Undo of a drop, with typing right behind it, still puts each comment back on its own words.
#[gpui::test]
fn typing_right_after_an_undone_drop_keeps_each_comment_on_its_words(cx: &mut TestAppContext) {
    use crate::design::motion;
    use delu_doc::editor::core::{Pos, Selection};
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx, [dragged, other]) = open_twice(cx);
    drag_the_rent(&ws, cx);
    let target = block_with_text(&ws, cx, "six the rent");
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            assert!(e.core.undo(), "the move is one undo step");
            e.changed(window, cx);
        });
    });
    cx.run_until_parked();
    // the caret goes to the end of the target's paragraph, and typing follows at once
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(target, e.core.len_of(target)));
            window.focus(&e.focus, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_input(" nine");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(mirror_of(&ws, cx).contains("eight nine"));
    assert_on(&ws, cx, &dragged, ("sample ", " four"));
    assert_on(&ws, cx, &other, ("The last line has ", " too."));
    motion::set_test_level(None);
}

/// A comment deleted with its Undo still on offer goes with its dragged words, not to the same
/// words elsewhere.
#[gpui::test]
fn a_deleted_comment_on_offer_goes_with_its_dragged_words(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx, [dragged, other]) = open_twice(cx);
    ws.update(cx, |w, cx| w.reader_delete(&dragged, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    drag_the_rent(&ws, cx);
    ws.update(cx, |w, cx| w.reader_undo(&dragged, cx));
    cx.run_until_parked();
    assert_on(&ws, cx, &dragged, ("six ", " seven"));
    assert_on(&ws, cx, &other, ("The last line has ", " too."));
    motion::set_test_level(None);
}

/// A drop moves the comments it touched and no other: one elsewhere on the very words that are
/// dragged stays where it is, and only the touched comment is written beside the sync.
#[gpui::test]
fn a_word_drop_moves_only_the_comments_it_touched(cx: &mut TestAppContext) {
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    let mut note = "# N\n\nsample the rent four\n\nsix seven eight\n".to_owned();
    for i in 0..20 {
        note.push_str(&format!("\nLine {i} holds claim {i} about the rent.\n"));
    }
    let (ws, cx) = open_with_text(cx, &note);
    draw(cx, &ws, (1440., 900.));
    // (quote, the words before it, the words after it)
    let mut places = vec![(
        "the rent".to_owned(),
        "sample ".to_owned(),
        " four".to_owned(),
    )];
    for i in [3, 7] {
        let before = format!("Line {i} holds claim {i} about ");
        places.push(("the rent".to_owned(), before, ".".to_owned()));
    }
    for i in 0..18 {
        let before = format!("Line {i} holds ");
        places.push((format!("claim {i}"), before, " about".to_owned()));
    }
    cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            let path = w.reader.path.clone().expect("a note is open");
            let bridge = w.reader.bridge.as_mut().expect("bridge");
            for (quote, before, after) in &places {
                bridge
                    .annotate_user(&path, Kind::Comment, quote, before, after, "c")
                    .expect("the comment");
            }
            w.reader_refresh(cx);
        })
    });
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
    };
    settle(cx);
    draw(cx, &ws, (1440., 900.));
    let writes = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let bridge = w.reader.bridge.as_ref().expect("bridge");
            bridge.work_counts().append_writes
        })
    };
    let before_writes = writes(&ws, cx);

    let source = block_with_text(&ws, cx, "sample the rent");
    let target = block_with_text(&ws, cx, "six seven");
    let at = body_text(&ws, cx, source)
        .find("the rent")
        .expect("the moved words");
    select_text(&ws, cx, source, at, at + "the rent".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, at + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let slot = body_text(&ws, cx, target)
        .find("seven")
        .expect("the target word");
    let aim = caret_point(&ws, cx, target, slot) + point(px(1.), px(6.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(
        mirror_of(&ws, cx).contains("six the rent"),
        "a drop that took a comment along syncs at once"
    );
    settle(cx);
    assert!(body_text(&ws, cx, target).contains("the rent"));

    assert_eq!(
        writes(&ws, cx) - before_writes,
        2,
        "the sync's one write and the touched comment's"
    );
    let found = ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("bridge");
        bridge.annotations(&path)
    });
    assert_eq!(found.len(), places.len());
    for (quote, before, after) in &places[1..] {
        assert!(
            found.iter().any(|a| a.anchor.exact == *quote
                && a.anchor.prefix.ends_with(before.as_str())
                && a.anchor.suffix.starts_with(after.as_str())),
            "{quote:?} stays after {before:?}: {found:?}"
        );
    }
    assert!(
        found.iter().any(|a| a.anchor.exact == "the rent"
            && a.anchor.prefix.ends_with("six ")
            && a.anchor.suffix.starts_with(" seven")),
        "the dragged comment went with its words: {found:?}"
    );
    motion::freeze(None);
    motion::set_test_level(None);
}

/// The phone toolbar's "+" opens the block menu wherever the caret is, types nothing, and never
/// takes a word with it: the word still being composed is kept, also in the title, and so is a
/// selection.
#[gpui::test]
fn the_toolbar_plus_opens_the_menu_and_keeps_every_word(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection, TITLE};
    use gpui::EntityInputHandler as _;
    for (case, title, compose) in [
        ("a composing word", false, true),
        ("right after a word", false, false),
        ("over a selection", false, false),
        // last: it is the one that changes the title
        ("in the title", true, true),
    ] {
        let (ws, cx) = open_with_text(cx, "still\n");
        draw(cx, &ws, (390., 844.));
        let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
        cx.update(|window, cx| window.focus(&ed.read(cx).focus.clone(), cx));
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                let body = e.core.units()[1].id;
                // the cases share one saved note: each starts from the same body
                e.core.sel = Selection {
                    anchor: Pos::new(body, 0),
                    head: Pos::new(body, e.core.len_of(body)),
                };
                e.replace_text_in_range(None, "still", window, cx);
                let block = if title { TITLE } else { body };
                e.core.sel = Selection::caret(Pos::new(block, e.core.len_of(block)));
                if !title {
                    e.replace_text_in_range(None, " ", window, cx);
                }
                if compose {
                    e.replace_and_mark_text_in_range(None, "walking", None, window, cx);
                } else {
                    e.replace_text_in_range(None, "walking", window, cx);
                }
                if case == "over a selection" {
                    e.core.sel.anchor = Pos::new(body, 0);
                }
                e.touch_add_block(window, cx);
            });
        });
        ed.read_with(cx, |e, _| {
            let head = e.core.text_of(TITLE).expect("title").text.clone();
            let body = e
                .core
                .text_of(e.core.units()[1].id)
                .expect("body")
                .text
                .clone();
            let want = if title {
                ("Parkingwalking", "still")
            } else {
                ("Parking", "still walking")
            };
            assert_eq!((head.as_str(), body.as_str()), want, "{case}");
            assert!(e.slash.is_some(), "{case}: the menu is open");
        });
    }
}

/// A selection handle dragged up over the date line stops at the start of the body; only the
/// title's own letters take it into the title.
#[gpui::test]
fn a_handle_dragged_under_the_title_stops_at_the_body(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection, TITLE};
    let (ws, cx) = open_with_text(cx, "# A long title here\n\nfirst words of the body\n");
    draw(cx, &ws, (390., 844.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let body = ed.read_with(cx, |e, _| e.core.units()[1].id);
    let title_end = caret_point(&ws, cx, TITLE, "A long title here".len());
    let start = caret_point(&ws, cx, body, 0);
    let title = ed.read_with(cx, |e, _| {
        e.cache
            .borrow()
            .get(&TITLE)
            .expect("the title was laid out")
            .bounds
    });
    assert!(title.bottom() < start.y, "there is room under the title");
    let mut drag = |p: gpui::Point<gpui::Pixels>| {
        ed.update(cx, |e, cx| {
            e.core.sel = Selection {
                anchor: Pos::new(body, 6),
                head: Pos::new(body, 11),
            };
            e.touch_drag_edge(true, p, cx);
            e.touch_sel_drag_end(cx);
            e.core.sel.head
        })
    };
    let under = point(title_end.x - px(60.), title.bottom() + px(2.));
    assert_eq!(drag(under), Pos::new(body, 0), "under the title");
    let on = point(title_end.x - px(60.), title.center().y);
    let head = drag(on);
    assert_eq!(head.block, TITLE, "on the title");
    assert!(
        head.offset < "A long title here".len(),
        "at the letter under it: {head:?}"
    );
}

/// An inline formula sits on the baseline of the words around it, in headings, lists, quotes and
/// table cells and at every text size, and one no taller than the words leaves the line as it was.
#[gpui::test]
fn inline_formulas_sit_on_the_text_baseline(cx: &mut TestAppContext) {
    let note = "# Parking\n\n## Part $x_i$ two\n\n### Part $x$ three\n\nBody $x$ and $a_j$ words.\n\n\
                - item $x$ words\n\n> quote $x$ words\n\n| cell $x$ | b |\n| --- | --- |\n| c | d $y_1$ |\n\n\
                Tall $\\frac{a}{b}$ words.\n";
    let (ws, cx) = open_with_text(cx, note);
    for (step, height) in [(0, 1600.), (1, 1601.)] {
        if step == 1 {
            crate::themes::set_doc_size("large");
        }
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., height));
        let probes = crate::editor::text::deco_probe::take();
        let of = |kind: &'static str| {
            probes
                .iter()
                .filter(move |p| p.1 == kind)
                .map(|p| ((p.0, p.2.start), (p.3, p.4)))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let (formulas, rows) = (of("formula"), of("formula-text"));
        assert_eq!(formulas.len(), 9, "every formula was painted: {formulas:?}");
        let mut taller = 0;
        for (at, (formula, _)) in &formulas {
            let (text, line_height) = rows[at];
            let off = f32::from(formula.origin.y - text.origin.y);
            assert!(
                off.abs() < 0.01,
                "step {step}, {at:?}: {off} off the baseline"
            );
            if f32::from(text.size.height) > line_height + 0.01 {
                taller += 1;
            }
        }
        assert_eq!(taller, 1, "step {step}: only the fraction grows its line");
    }
    crate::themes::set_doc_size("");
}

/// A formula in a line is laid out at the size of its words, in every kind of block and at every
/// text size; a block formula keeps its own size and follows the text size setting.
#[gpui::test]
fn formulas_take_the_size_of_the_text_around_them(cx: &mut TestAppContext) {
    let note = "# Parking\n\n## Part $x$ two\n\n### Part $x$ three\n\nBody $x$ words.\n\n- item $x$\n\n\
                > quote $x$\n\n| cell $x$ | b |\n| --- | --- |\n| c | d |\n\n$x \\tag{1}$\n";
    let (ws, cx) = open_with_text(cx, note);
    let mut block = vec![];
    for (step, height) in [(0, 1600.), (1, 1601.)] {
        if step == 1 {
            crate::themes::set_doc_size("large");
        }
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., height));
        let probes = crate::editor::text::deco_probe::take();
        let per_px: std::collections::BTreeMap<_, _> = probes
            .iter()
            .filter(|p| p.1 == "formula")
            .map(|p| ((p.0, p.2.start), p.4))
            .collect();
        assert_eq!(per_px.len(), 6, "every formula was painted: {per_px:?}");
        let body = per_px.values().next().copied().unwrap_or_default();
        assert!(
            per_px.values().all(|size| (size - body).abs() < 0.001),
            "step {step}: each formula goes by its own words: {per_px:?}"
        );
        block.extend(
            probes
                .iter()
                .rev()
                .find(|p| p.1 == "block-formula")
                .map(|p| p.4),
        );
    }
    let setting = crate::themes::doc_len(18.) / 18.;
    crate::themes::set_doc_size("");
    assert!(setting > 1., "the setting grew the text: {setting}");
    let [small, large] = block[..] else {
        panic!("the block formula was painted each time: {block:?}");
    };
    assert!(
        (large / small - setting).abs() < 0.01,
        "{small} to {large} with the text at {setting}"
    );
}

/// Hands the note in `ws` a paste as the platform delivers one (the web's `paste` event), with
/// the formatted flavour beside the text, and gives back the note's blocks: their kind and text.
fn platform_paste(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    text: &str,
    html: &str,
) -> Vec<(crate::model::BlockKind, String)> {
    let string = gpui::ClipboardString::new(text.into()).with_html(html.into());
    let item = gpui::ClipboardItem {
        entries: vec![gpui::ClipboardEntry::String(string)],
    };
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            window.focus(&gpui::Focusable::focus_handle(e, cx), cx);
            gpui::EntityInputHandler::paste(e, item, window, cx);
        })
    });
    draw(cx, ws, (1440., 900.));
    ed.read_with(cx, |e, _| {
        let mut blocks = vec![];
        e.core.doc.for_each_block(|b| {
            let formulas: String = b
                .text
                .spans()
                .filter_map(|(_, m)| m.inline.as_ref().and_then(|i| i.equation()))
                .map(|src| format!(" [{src}]"))
                .collect();
            blocks.push((
                b.kind.clone(),
                b.text.text.replace('\u{fffc}', "") + &formulas,
            ));
        });
        blocks.retain(|(_, text)| !text.is_empty());
        blocks
    })
}

/// What a browser hands over for a copied page: its words, and beside them the formatted flavour.
const COPIED_TEXT: &str = "Shopping\nPears\nWash them\nThe area is $x^2$ here.";
const COPIED_HTML: &str = "<h2>Shopping</h2><ul><li>Pears</li></ul><ol><li>Wash them</li></ol>\
                           <p>The area is $x^2$ here.</p>";

/// The platform's own paste keeps headings, lists and formulas, as ⌘V does everywhere else.
#[gpui::test]
fn a_platform_paste_keeps_headings_lists_and_formulas(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (1440., 900.));
    // words without a formula in them: the formatted flavour says what they are
    let (words, _) = COPIED_TEXT.rsplit_once('\n').expect("lines");
    let (page, _) = COPIED_HTML.split_once("<p>").expect("a paragraph");
    let blocks = platform_paste(&ws, cx, words, page);
    assert!(
        matches!(
            blocks.as_slice(),
            [
                (BlockKind::Heading { level: 2, .. }, a),
                (BlockKind::Bullet, b),
                (BlockKind::Ordered { .. }, c),
            ] if a == "Shopping" && b == "Pears" && c == "Wash them"
        ),
        "{blocks:?}"
    );
    let blocks = platform_paste(
        &ws,
        cx,
        "The area is $x^2$ here.",
        "<p>The area is x2 here.</p>",
    );
    assert!(
        blocks.iter().any(|(_, text)| text.ends_with("[x^2]")),
        "{blocks:?}"
    );
}

/// A formula in the plain copy keeps the formatted copy's headings and lists, and is a formula
/// (`platform_paste` lists a block's formulas after its words).
#[gpui::test]
fn a_paste_with_a_formula_keeps_headings_and_lists(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (1440., 900.));
    let blocks = platform_paste(&ws, cx, COPIED_TEXT, COPIED_HTML);
    assert!(
        matches!(
            blocks.as_slice(),
            [
                (BlockKind::Heading { level: 2, .. }, a),
                (BlockKind::Bullet, b),
                (BlockKind::Ordered { .. }, c),
                (BlockKind::Text, d),
            ] if a == "Shopping" && b == "Pears" && c == "Wash them" && d == "The area is  here. [x^2]"
        ),
        "{blocks:?}"
    );
}

/// Paste as plain text stays plain: ⇧ held with ⌘ keeps the words and drops the formatting.
#[gpui::test]
fn a_plain_platform_paste_stays_plain(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (1440., 900.));
    cx.simulate_modifiers_change(gpui::Modifiers {
        shift: true,
        platform: true,
        ..Default::default()
    });
    let blocks = platform_paste(&ws, cx, COPIED_TEXT, COPIED_HTML);
    assert!(
        blocks.iter().all(|(kind, _)| *kind == BlockKind::Text),
        "{blocks:?}"
    );
    assert!(
        blocks
            .iter()
            .any(|(_, text)| text == "The area is $x^2$ here."),
        "{blocks:?}"
    );
}

/// Where a tap lands outside the open list: the title, above the text.
fn tap_the_title(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let at = caret_point(ws, cx, delu_doc::editor::core::TITLE, 0);
    let at = point(at.x + px(4.), at.y + px(4.));
    phone_touch(cx, 7, gpui::TouchPhase::Started, at);
    phone_touch(cx, 7, gpui::TouchPhase::Ended, at);
    draw(cx, ws, (390., 844.));
}

/// The caret at `offset` of `block`, the keys in the note.
fn caret_in(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) {
    use delu_doc::editor::core::{Pos, Selection};
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, offset));
            e.changed(window, cx);
        });
    });
    draw(cx, ws, (390., 844.));
}

/// The open list: the link picker or the "+" menu.
fn a_list_is_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (bool, bool) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        (e.mention.is_some(), e.slash.is_some())
    })
}

/// The keyboard bar's Link and "+" keys, as the bar runs them.
fn bar_key(ws: &Entity<Workspace>, cx: &mut VisualTestContext, key: &str) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| match key {
            "Link" => e.open_note_link(window, cx),
            _ => e.touch_add_block(window, cx),
        });
    });
    draw(cx, ws, (390., 844.));
}

fn phone_note(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(
        cx,
        &[
            ("Alpha".to_owned(), "# Alpha\n\nhello\n".to_owned()),
            ("Ideas".to_owned(), "# Ideas\n\nwords\n".to_owned()),
        ],
    );
    ws.update_in(cx, |w, window, cx| {
        let alpha = w.entries.iter().find(|e| e.meta.rel == "Alpha.md");
        let id = alpha.expect("the note is listed").id.clone();
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    (ws, cx)
}

/// Link and "+" open their lists without typing "@" or "/": closed without a choice, by a tap
/// outside, Esc or the hide key, the note is as it was and they left no undo step.
#[gpui::test]
fn the_bar_buttons_type_nothing_of_their_own(cx: &mut TestAppContext) {
    crate::delu_mobile::set_keyboard(300.);
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    let was = note_markdown_of(&ws, cx);
    for key in ["Link", "+"] {
        for how in ["tap outside", "Esc", "hide key"] {
            caret_in(&ws, cx, body, "hello".len());
            bar_key(&ws, cx, key);
            let open = (key == "Link", key == "+");
            assert_eq!(a_list_is_open(&ws, cx), open, "{key}: its list is open");
            assert_eq!(body_text(&ws, cx, body), "hello", "{key} typed nothing");
            match how {
                "tap outside" => tap_the_title(&ws, cx),
                "Esc" => cx.simulate_keystrokes("escape"),
                _ => {
                    let at = cx.debug_bounds("tb-hide").expect("Hide keyboard").center();
                    phone_touch(cx, 8, gpui::TouchPhase::Started, at);
                    phone_touch(cx, 8, gpui::TouchPhase::Ended, at);
                }
            }
            draw(cx, &ws, (390., 844.));
            if key == "Link" || how != "hide key" {
                assert_eq!(a_list_is_open(&ws, cx), (false, false), "{key}, {how}");
            }
            assert_eq!(body_text(&ws, cx, body), "hello", "{key}, {how}");
        }
    }
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, body), "hello", "nothing to undo");
    assert_eq!(note_markdown_of(&ws, cx), was);
    crate::delu_mobile::set_keyboard(0.);
}

/// "+" on a code block, or on a title with nothing under it, adds its line only with what is
/// chosen or typed: closed without a choice, the note is as it was.
#[gpui::test]
fn the_plus_button_on_code_adds_its_line_only_with_the_choice(cx: &mut TestAppContext) {
    plus_adds_its_line_with_the_choice(cx, "# Alpha\n\n```\ncode\n```\n", "code");
}

/// The note's title is its file's name; the divider under it takes no writing.
#[gpui::test]
fn the_plus_button_on_the_title_adds_its_line_only_with_the_choice(cx: &mut TestAppContext) {
    plus_adds_its_line_with_the_choice(cx, "***\n", "Parking");
}

fn plus_adds_its_line_with_the_choice(cx: &mut TestAppContext, text: &str, at: &str) {
    use crate::editor::menus::SlashKind;
    use crate::model::BlockKind;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (390., 844.));
    let block = if at == "code" {
        block_with_text(&ws, cx, at)
    } else {
        crate::editor::core::TITLE
    };
    let was = note_markdown_of(&ws, cx);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let lines = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.core.units().len());
    let before = lines(cx);
    for how in ["Esc", "backspace"] {
        caret_in(&ws, cx, block, at.len());
        bar_key(&ws, cx, "+");
        assert_eq!(a_list_is_open(&ws, cx), (false, true), "{at}");
        assert_eq!(lines(cx), before, "{at}: no line yet");
        cx.simulate_keystrokes(if how == "Esc" { "escape" } else { how });
        draw(cx, &ws, (390., 844.));
        assert_eq!(a_list_is_open(&ws, cx), (false, false), "{at}, {how}");
        assert_eq!(lines(cx), before, "{at}, {how}");
        assert_eq!(note_markdown_of(&ws, cx), was, "{at}, {how}");
    }
    // Typing filters the list on a line of its own, never in the title or the code.
    caret_in(&ws, cx, block, 1);
    bar_key(&ws, cx, "+");
    cx.simulate_input("to");
    draw(cx, &ws, (390., 844.));
    assert_eq!(a_list_is_open(&ws, cx), (false, true), "{at}");
    assert_eq!(body_text(&ws, cx, block), at);
    assert_eq!(lines(cx), before + 1, "{at}");
    ed.update_in(cx, |e, window, cx| e.run_slash(SlashKind::Todo, window, cx));
    draw(cx, &ws, (390., 844.));
    ed.read_with(cx, |e, _| {
        let line = e.core.block(e.core.sel.head.block).expect("the new line");
        assert_eq!(line.kind, BlockKind::Todo { done: false }, "{at}");
        assert!(line.text.is_empty(), "{at}");
    });
    assert_eq!(lines(cx), before + 1, "{at}");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// With nothing typed for the list Link or "+" opened, Backspace closes it and leaves the
/// writer's own text, over a selection too.
#[gpui::test]
fn backspace_at_an_untouched_list_closes_only_the_list(cx: &mut TestAppContext) {
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    for key in ["Link", "+"] {
        for backspace in ["backspace", "alt-backspace", "cmd-backspace"] {
            caret_in(&ws, cx, body, "hello".len());
            bar_key(&ws, cx, key);
            cx.simulate_keystrokes(backspace);
            draw(cx, &ws, (390., 844.));
            assert_eq!(
                a_list_is_open(&ws, cx),
                (false, false),
                "{key}, {backspace}"
            );
            assert_eq!(body_text(&ws, cx, body), "hello", "{key}, {backspace}");
        }
    }
    select_text(&ws, cx, body, 0, 5);
    bar_key(&ws, cx, "Link");
    cx.simulate_keystrokes("backspace");
    draw(cx, &ws, (390., 844.));
    assert_eq!(a_list_is_open(&ws, cx), (false, false));
    assert_eq!(body_text(&ws, cx, body), "hello");
    // With no list, it deletes as ever.
    caret_in(&ws, cx, body, "hello".len());
    cx.simulate_keystrokes("backspace");
    assert_eq!(body_text(&ws, cx, body), "hell");
}

/// Android's Back leaves the note with the picker open: the note's file is as it was.
#[gpui::test]
fn back_from_the_link_picker_leaves_the_file_alone(cx: &mut TestAppContext) {
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let was = note_markdown_of(&ws, cx);
    caret_in(&ws, cx, body, "hello".len());
    bar_key(&ws, cx, "Link");
    ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
    cx.run_until_parked();
    crate::clock::advance(std::time::Duration::from_secs(5));
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(a_list_is_open(&ws, cx), (false, false));
    assert_eq!(note_markdown_of(&ws, cx), was);
}

/// What the person typed stays when the list is closed, an "@" of their own included; a pick
/// takes what was typed to find the note.
#[gpui::test]
fn what_was_typed_stays_and_a_pick_takes_the_search(cx: &mut TestAppContext) {
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    let link = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.core
                .text_of(body)
                .and_then(|t| t.runs.iter().find_map(|r| r.marks.link.clone()))
        })
    };

    // their own "@"
    caret_in(&ws, cx, body, "hello".len());
    cx.simulate_input(" @Id");
    assert_eq!(a_list_is_open(&ws, cx), (true, false));
    tap_the_title(&ws, cx);
    assert_eq!(a_list_is_open(&ws, cx), (false, false));
    assert_eq!(body_text(&ws, cx, body), "hello @Id");

    // typed after the button
    caret_in(&ws, cx, body, "hello @Id".len());
    bar_key(&ws, cx, "Link");
    cx.simulate_input(" Ide");
    tap_the_title(&ws, cx);
    assert_eq!(body_text(&ws, cx, body), "hello @Id Ide");

    // a pick replaces what was typed to find it
    caret_in(&ws, cx, body, "hello @Id Ide".len());
    cx.simulate_input(" ");
    bar_key(&ws, cx, "Link");
    cx.simulate_input("Ide");
    cx.simulate_keystrokes("enter");
    assert_eq!(body_text(&ws, cx, body), "hello @Id Ide Ideas");
    assert_eq!(link(&ws, cx).as_deref(), Some("delu-wiki:Ideas"));
}

/// "Link to a note" over chosen words, then a search typed: the pick links the words and the
/// search is not left behind them.
#[gpui::test]
fn a_search_typed_over_chosen_words_goes_with_the_pick(cx: &mut TestAppContext) {
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    caret_in(&ws, cx, body, 0);
    select_text(&ws, cx, body, 0, "hello".len());
    bar_key(&ws, cx, "Link");
    cx.simulate_input("Ide");
    cx.simulate_keystrokes("enter");
    assert_eq!(body_text(&ws, cx, body), "hello");
}

/// The "+" menu filters by what is typed after it, and a choice takes that away.
#[gpui::test]
fn a_block_chosen_after_the_plus_key_leaves_no_search(cx: &mut TestAppContext) {
    use delu_doc::model::BlockKind;
    let (ws, cx) = phone_note(cx);
    let body = block_with_text(&ws, cx, "hello");
    caret_in(&ws, cx, body, "hello".len());
    bar_key(&ws, cx, "+");
    cx.simulate_input("to-do");
    cx.simulate_keystrokes("enter");
    assert_eq!(a_list_is_open(&ws, cx), (false, false));
    assert_eq!(body_text(&ws, cx, body), "hello");
    let todo = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let id = e.core.sel.head.block;
        matches!(e.core.kind_of(id), Some(BlockKind::Todo { .. }))
    });
    assert!(todo, "the caret is in the new to-do");
}

fn note_markdown_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let text = w
            .store
            .with(Some(&w.store.key(&id)), |s| Ok(s.markdown_text(&id)));
        text.ok().flatten().expect("a Markdown note")
    })
}

/// A copied link and formula stay in words in a code block, pasted and pasted as plain text,
/// and the editor is told how this note's file names a file or a mention.
#[gpui::test]
fn chips_pasted_into_code_stay_in_words(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    use gpui::Focusable as _;
    let (ws, cx) = open_with_text(
        cx,
        "See [this](https://example.com) $x^2$\n\n```\ncode\n```\n",
    );
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let (line, code) = ed.read_with(cx, |e, _| {
        assert!(e.core.address_of.is_some());
        (e.core.doc.blocks[0].id, e.core.doc.blocks[1].id)
    });
    let select = |cx: &mut VisualTestContext, from: Pos, to: Pos| {
        cx.update(|window, cx| {
            window.focus(&ed.read(cx).focus_handle(cx), cx);
            ed.update(cx, |e, cx| {
                e.core.sel = Selection {
                    anchor: from,
                    head: to,
                };
                cx.notify();
            });
        });
        draw(cx, &ws, (1440., 900.));
    };
    let end = ed.read_with(cx, |e, _| e.core.len_of(line));
    select(cx, Pos::new(line, 0), Pos::new(line, end));
    cx.simulate_keystrokes("cmd-c");
    for paste in ["cmd-v", "cmd-shift-v"] {
        select(cx, Pos::new(code, 4), Pos::new(code, 4));
        cx.simulate_keystrokes(paste);
        cx.run_until_parked();
        ed.read_with(cx, |e, _| {
            let text = &e.core.text_of(code).expect("the code block").text;
            assert_eq!(text, "codeSee [this](https://example.com) $x^2$", "{paste}");
        });
        cx.update(|_, cx| ed.update(cx, |e, _| assert!(e.core.undo())));
    }
}

/// A copied mention says the name its page has now, as its chip does.
#[gpui::test]
fn a_copied_mention_says_the_pages_current_name(cx: &mut TestAppContext) {
    use crate::editor::links::DocRef;
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, "x\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let copied = cx.update(|_, cx| {
        ed.update(cx, |e, cx| {
            let page = DocRef {
                id: "page".into(),
                title: "New name".into(),
                icon: None,
                folder: false,
                modified: 0,
                opened: 0,
            };
            e.set_links_shared("me".into(), std::rc::Rc::new(vec![page]), cx);
            let line = e.core.doc.blocks[0].id;
            e.core.sel = Selection::caret(Pos::new(line, 0));
            e.core.insert_doc_link(&delu_doc::model::InlineDocLink {
                id: "page".into(),
                title: "Old name".into(),
            });
            e.core.sel = Selection {
                anchor: Pos::new(line, 0),
                head: Pos::new(line, e.core.len_of(line)),
            };
            e.core.copied().expect("a selection").0
        })
    });
    assert_eq!(copied, "New namex");
}
