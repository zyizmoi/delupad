//! Undo, save, the writing surface, IME and refused files.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    block_with_text, body_text, caret_point, draw, full_key_press, full_return_press, long_note,
    note_markdown, note_snapshot, open, open_bytes_with, open_files, open_with_note,
    open_with_text, open_with_two_notes, overlap, painted_glyphs_at, phone_touch, quotes_of,
    seed_comments, select_text, select_words, shape_of, text_block, text_blocks, utf16,
};
use crate::app::{View, Workspace};
use gpui::{Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, point, px, size};

/// The handle menu of one of several selected blocks acts on all of them; the menu of a block
/// outside the selection takes that block alone.
#[gpui::test]
fn the_block_menu_acts_on_every_selected_block(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    use crate::editor::view::BlockAct;
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "- one\n- two\n- three\n\nafter\n");
    draw(cx, &ws, (1440., 900.));
    let (ed, ids) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let ids: Vec<_> = ed.read(cx).core.doc.blocks.iter().map(|b| b.id).collect();
        (ed, ids)
    });
    let (one, two, three, after) = (ids[0], ids[1], ids[2], ids[3]);
    let open_menu = |cx: &mut VisualTestContext, on| {
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(after, 0));
            e.core.select_blocks(one, three);
            e.open_block_menu(on, false, cx);
        });
    };
    let selected = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.core.block_sel_ids());

    open_menu(cx, two);
    assert_eq!(selected(cx), [one, two, three], "the selection stays");
    open_menu(cx, after);
    assert_eq!(selected(cx), [after], "another block's menu takes it alone");

    // Text selected from one block into another counts as those blocks, whichever way it was
    // dragged; an end at the start of a block takes none of it.
    let text_menu = |cx: &mut VisualTestContext, anchor, head, on| {
        ed.update(cx, |e, cx| {
            e.core.clear_block_sel();
            e.core.sel = Selection { anchor, head };
            e.open_block_menu(on, false, cx);
        });
    };
    text_menu(cx, Pos::new(one, 1), Pos::new(three, 2), two);
    assert_eq!(selected(cx), [one, two, three], "text over three blocks");
    text_menu(cx, Pos::new(three, 0), Pos::new(one, 1), two);
    assert_eq!(selected(cx), [one, two], "none of the third is selected");
    text_menu(cx, Pos::new(one, 1), Pos::new(two, 2), after);
    assert_eq!(
        selected(cx),
        [after],
        "a block outside the text takes itself"
    );

    open_menu(cx, two);
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.block_menu_action(
                two,
                BlockAct::Turn(BlockKind::Todo { done: false }),
                window,
                cx,
            )
        })
    });
    let kinds = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            e.core
                .doc
                .blocks
                .iter()
                .map(|b| matches!(b.kind, BlockKind::Todo { .. }))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        kinds(cx)[..4],
        [true, true, true, false],
        "all three turned"
    );

    open_menu(cx, two);
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.block_menu_action(two, BlockAct::Copy, window, cx)
        })
    });
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default();
    for word in ["one", "two", "three"] {
        assert!(copied.contains(word), "{copied}");
    }

    open_menu(cx, two);
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.block_menu_action(two, BlockAct::Delete, window, cx)
        })
    });
    ed.read_with(cx, |e, _| {
        let left: Vec<_> = e
            .core
            .doc
            .blocks
            .iter()
            .map(|b| b.text.text.clone())
            .collect();
        assert_eq!(left, ["after"], "all three deleted");
    });
}

/// A Markdown file cannot keep heading numbers, so "1. " typed on its heading stays text.
#[gpui::test]
fn a_number_typed_on_a_markdown_heading_stays_text(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "## Plan\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            let heading = e.core.doc.blocks[0].id;
            e.core.sel = Selection::caret(Pos::new(heading, 0));
            window.focus(&gpui::Focusable::focus_handle(e, cx), cx);
        });
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("1. ");
    draw(cx, &ws, (1440., 900.));
    ed.read_with(cx, |e, _| {
        let b = &e.core.doc.blocks[0];
        assert!(
            matches!(
                b.kind,
                BlockKind::Heading {
                    level: 2,
                    seq_auto: false
                }
            ),
            "{:?}",
            b.kind
        );
        assert_eq!(b.text.text, "1. Plan");
    });
}

/// What the open note's file holds.
fn note_file(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let text = w
            .store
            .with(Some(&w.store.key(&id)), |s| Ok(s.markdown_text(&id)));
        text.ok().flatten().expect("a Markdown note")
    })
}

/// `---`, keys and `---` typed at the top of a Markdown note are its front matter: out of the
/// page, above the body in the file, and back as typed after one Undo.
#[gpui::test]
fn front_matter_typed_at_the_top_is_saved_as_properties(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            window.focus(&gpui::Focusable::focus_handle(e, cx), cx);
        });
    });
    draw(cx, &ws, (1440., 900.));
    for (i, line) in ["---", "title: Front matter test", "tags: qa", "---"]
        .into_iter()
        .enumerate()
    {
        cx.simulate_input(line);
        if i == 1 || i == 2 {
            cx.simulate_keystrokes("enter");
        }
        draw(cx, &ws, (1440., 900.));
    }
    cx.simulate_input("A paragraph.");
    draw(cx, &ws, (1440., 900.));
    save_now(&ws, cx);
    let file = note_file(&ws, cx);
    assert!(
        file.starts_with("---\ntitle: Front matter test\ntags: qa\n---\n"),
        "{file:?}"
    );
    assert!(file.trim_end().ends_with("A paragraph."), "{file:?}");
    ed.read_with(cx, |e, _| {
        assert_eq!(e.core.doc.blocks.len(), 1, "gone from the page");
    });
    // The typing undone, then the step that took the lines out.
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.core.undo();
            e.core.undo();
            e.changed(window, cx);
        })
    });
    draw(cx, &ws, (1440., 900.));
    save_now(&ws, cx);
    let file = note_file(&ws, cx);
    assert!(
        file.contains("tags: qa") && !file.starts_with("---\ntitle"),
        "back in the page: {file:?}"
    );
}

/// A paste the platform delivers itself (the web's `paste` event) is read as ⌘V reads one:
/// Markdown, formatted text and pictures, not characters typed in.
#[gpui::test]
fn the_platforms_own_paste_reads_what_a_paste_reads(cx: &mut TestAppContext) {
    use delu_doc::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let paste = |item: gpui::ClipboardItem, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                window.focus(&e.focus_handle(cx), cx);
                gpui::EntityInputHandler::paste(e, item, window, cx);
            })
        });
        draw(cx, &ws, (1440., 900.));
    };
    paste(
        gpui::ClipboardItem::new_string("## A heading\n\n- **bold** item".into()),
        cx,
    );
    ed.read_with(cx, |e, _| {
        let blocks = &e.core.doc.blocks;
        assert!(matches!(
            blocks[0].kind,
            BlockKind::Heading { level: 2, .. }
        ));
        assert_eq!(blocks[1].kind, BlockKind::Bullet);
        assert_eq!(blocks[1].text.text, "bold item");
    });
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0aIDATx\x9cc\0\x01\0\0\x05\0\x01\x0d\x0a\x2d\xb4\0\0\0\0IEND\xaeB\x60\x82";
    let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
    paste(gpui::ClipboardItem::new_image(&picture), cx);
    ed.read_with(cx, |e, _| {
        let mut pictures = 0;
        e.core.doc.for_each_block(|b| {
            pictures += usize::from(matches!(b.kind, BlockKind::Image { .. }));
        });
        assert_eq!(pictures, 1);
    });
}

/// The web and Android clipboards keep the text alone: a paste of that same text still gives the
/// copied blocks back, links and toggles with them, and any other text is read as text.
#[gpui::test]
fn a_copy_of_blocks_comes_back_whole_from_a_clipboard_of_text(cx: &mut TestAppContext) {
    use crate::editor::keymap as k;
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(
        cx,
        "See [docs](https://example.com)\n\n> [!note]- Toggle head\n> hidden line\n\nafter\n",
    );
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let shape = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            let (mut links, mut toggles) = (0, 0);
            e.core.doc.for_each_block(|b| {
                links += b
                    .text
                    .runs
                    .iter()
                    .filter(|r| r.marks.link.is_some())
                    .count();
                toggles += usize::from(matches!(b.kind, BlockKind::Callout { .. }));
            });
            (links, toggles)
        })
    };
    assert_eq!(shape(cx), (1, 1));
    // the first line and the toggle, copied, and the caret left at the end of the note
    let copy = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                window.focus(&e.focus_handle(cx), cx);
                let ids = &e.core.doc.blocks;
                let (first, toggle) = (ids[0].id, ids[1].id);
                e.core.select_blocks(first, toggle);
                cx.notify();
            })
        });
        draw(cx, &ws, (1440., 900.));
        cx.dispatch_action(k::Copy);
        ed.update(cx, |e, cx| {
            e.core.clear_block_sel();
            let last = e.core.doc.blocks.last().expect("a last line").id;
            e.core.caret_to_end_of(last);
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
    };
    let paste = |cx: &mut VisualTestContext| {
        cx.dispatch_action(k::Paste);
        draw(cx, &ws, (1440., 900.));
    };
    // what Android and the web keep of the copy
    copy(cx);
    let text = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("the copy's text");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    paste(cx);
    assert_eq!(shape(cx), (2, 2), "the link and the toggle came back");

    copy(cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("from elsewhere".into()));
    let before = shape(cx);
    paste(cx);
    assert_eq!(shape(cx), before, "other text is only text");
}

/// The macOS menu bar dims a row no listener takes: with the caret in the title, Link and Bold.
#[gpui::test]
fn a_title_takes_no_link_or_bold(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    use crate::editor::keymap as k;
    let (ws, cx) = open_with_text(cx, "body\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let mut offered = |in_title: bool| {
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                window.focus(&e.focus_handle(cx), cx);
                let block = if in_title {
                    TITLE
                } else {
                    e.core.doc.blocks[0].id
                };
                e.core.sel = Selection::caret(Pos::new(block, 0));
                cx.notify();
            })
        });
        draw(cx, &ws, (1440., 900.));
        cx.update(|window, cx| {
            (
                window.is_action_available(&k::Link, cx),
                window.is_action_available(&k::Bold, cx),
            )
        })
    };
    assert_eq!(offered(false), (true, true));
    let elsewhere = !cfg!(target_os = "macos");
    assert_eq!(offered(true), (elsewhere, elsewhere));
}

/// Copied from inside the title into the text, a paste here has every word: the title's part
/// first, then the text. The same from a clipboard that kept the text alone (Android, the web).
#[gpui::test]
fn a_copy_from_the_title_pastes_every_word(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    use crate::editor::keymap as k;
    let (ws, cx) = open_with_text(cx, "body line\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let lines = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            let mut lines = Vec::new();
            e.core
                .doc
                .for_each_block(|b| lines.push(b.text.text.clone()));
            lines
        })
    };
    // "king" of the title "Parking" and "body" of the first line
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            window.focus(&e.focus_handle(cx), cx);
            let first = e.core.doc.blocks[0].id;
            e.core.sel = Selection {
                anchor: Pos::new(TITLE, 3),
                head: Pos::new(first, 4),
            };
            cx.notify();
        })
    });
    draw(cx, &ws, (1440., 900.));
    cx.dispatch_action(k::Copy);
    let new_line = |cx: &mut VisualTestContext| {
        ed.update(cx, |e, cx| {
            let last = e.core.doc.blocks.last().expect("a last line").id;
            e.core.caret_to_end_of(last);
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
        cx.dispatch_action(k::Enter);
    };
    new_line(cx);
    cx.dispatch_action(k::Paste);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(lines(cx), ["body line", "king", "body"]);

    let text = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("the copy's text");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    new_line(cx);
    cx.dispatch_action(k::Paste);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(lines(cx), ["body line", "king", "body", "king", "body"]);
}

/// With the caret in a code block the macOS menu bar dims what would do nothing there: Link,
/// Bold and alignment. It can still be turned into a heading.
#[gpui::test]
fn a_code_block_takes_no_link_or_bold(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    use crate::editor::keymap as k;
    let (ws, cx) = open_with_text(cx, "body\n\n```\ncode\n```\n\n```\nmore\n```\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let mut offered = |from: usize, to: usize| {
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                window.focus(&e.focus_handle(cx), cx);
                let (a, b) = (e.core.doc.blocks[from].id, e.core.doc.blocks[to].id);
                e.core.sel = Selection {
                    anchor: Pos::new(a, 0),
                    head: Pos::new(b, 2),
                };
                cx.notify();
            })
        });
        draw(cx, &ws, (1440., 900.));
        cx.update(|window, cx| {
            [
                window.is_action_available(&k::Link, cx),
                window.is_action_available(&k::Bold, cx),
                window.is_action_available(&k::AlignLeft, cx),
                window.is_action_available(&k::TurnH1, cx),
            ]
        })
    };
    let elsewhere = !cfg!(target_os = "macos");
    assert_eq!(offered(0, 0), [true; 4]);
    assert_eq!(offered(1, 1), [elsewhere, elsewhere, elsewhere, true]);
    // two code blocks, all of it plain text; from the text into code, the text takes bold
    assert_eq!(offered(1, 2), [elsewhere, elsewhere, elsewhere, true]);
    assert_eq!(offered(0, 1), [true; 4]);
}

/// The bar over words selected in a code block has Copy, and Turn into behind Aa; nothing that
/// would do nothing there.
#[gpui::test]
fn the_bar_in_a_code_block_offers_no_link_highlight_or_formatting(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, "body\n\n```\nlet tea = 1;\n```\n");
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            window.focus(&e.focus_handle(cx), cx);
            let code = e.core.doc.blocks[1].id;
            e.core.sel = Selection {
                anchor: Pos::new(code, 4),
                head: Pos::new(code, 7),
            };
            cx.notify();
        })
    });
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("tb-copy").is_some(), "Copy stays");
    for gone in ["tb-highlight", "tb-note"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
    let aa = cx.debug_bounds("tb-format").expect("Aa on the bar");
    cx.simulate_click(aa.center(), Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("tb-turn").is_some(), "Turn into stays");
    for gone in ["tb-b", "tb-link", "tb-web-link", "tb-code", "tb-equation"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone}");
    }
}

/// Copy as Markdown leaves a picture's words, never its path; pasted back here, the picture.
#[gpui::test]
fn copy_as_markdown_brings_the_picture_back_here_only(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_text(cx, "before\n\n![My cat](.assets/cat.png)\n\nafter\n");
    // the keys as the app maps them at its start: ⌘ on the Mac, Ctrl elsewhere
    cx.update(|_, cx| crate::shortcuts::init(cx));
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let assets = crate::store::Store::assets_in(&crate::store::Store::active_dir());
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("cat.png"), b"png").unwrap();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.copy_as_markdown(cx));
        window.focus(&ed.read(cx).focus_handle(cx), cx);
    });
    cx.run_until_parked();
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default();
    assert!(copied.contains("My cat"), "{copied:?}");
    assert!(
        !copied.contains(".assets") && !copied.contains("cat.png"),
        "{copied:?}"
    );
    let pictures = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            let mut n = 0;
            e.core
                .doc
                .for_each_block(|b| n += usize::from(matches!(b.kind, BlockKind::Image { .. })));
            n
        })
    };
    let paste_at_end = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ed.update(cx, |e, cx| {
                let last = e.core.doc.blocks.last().unwrap().id;
                e.core.caret_to_end_of(last);
                e.changed(window, cx);
            });
        });
        draw(cx, &ws, (1440., 900.));
        cx.simulate_keystrokes("secondary-v");
        draw(cx, &ws, (1440., 900.));
    };
    let had = pictures(cx);
    paste_at_end(cx);
    assert_eq!(pictures(cx), had + 1, "the picture came back");
    // Gone from disk since: the caption and nothing else.
    std::fs::remove_file(assets.join("cat.png")).unwrap();
    paste_at_end(cx);
    assert_eq!(pictures(cx), had + 1);
}

/// Past the save delay, then a flush: what the file holds is what the app would keep.
fn save_now(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(crate::app::SAVE_DELAY * 2);
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
}

/// Return held down in the title: the first press moves into the body (by
/// design), and its text tail and held repeats must not split the body. The
/// file is read after a save, not before one is due.
#[gpui::test]
fn held_return_in_the_title_never_splits_the_body(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(
                crate::editor::core::TITLE,
                7,
            ));
            cx.notify();
        });
    });
    draw(cx, &ws, (1440., 900.));
    let (plain0, _, bytes0) = note_snapshot(&ws, cx);
    full_return_press(&ws, cx, (1440., 900.));
    save_now(&ws, cx);
    let (plain1, _, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(
        plain1, plain0,
        "the title's Return left the body text alone"
    );
    assert_eq!(bytes1, bytes0, "the file is byte for byte the same");
    // the phone's Return arrives as text
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(
                crate::editor::core::TITLE,
                7,
            ));
            gpui::EntityInputHandler::replace_text_in_range(e, None, "\n", window, cx);
        });
    });
    cx.run_until_parked();
    save_now(&ws, cx);
    let (plain2, _, bytes2) = note_snapshot(&ws, cx);
    assert_eq!(plain2, plain0, "the phone's Return too");
    assert_eq!(bytes2, bytes0, "and the file");
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert_ne!(
            ed.core.sel.head.block,
            crate::editor::core::TITLE,
            "setup: the first Return did move into the body"
        );
    });
}

/// Return in the link popup applies the link and closes the popup; that
/// press's tail and held repeat must not split the paragraph behind it.
#[gpui::test]
fn return_in_the_link_popup_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (1440., 900.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let start = text.find("parking quota").expect("the words");
    let range = start..start + "parking quota".len();
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.open_link_panel(block, range.clone(), false, window, cx)
        });
    });
    draw(cx, &ws, (1440., 900.));
    let link_focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .link_field
                .read(cx)
                .is_focused(window)
        })
    });
    assert!(link_focused, "setup: the link field holds the keys");
    cx.simulate_input("https://example.com/quota");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (plain0, _, _) = note_snapshot(&ws, cx);
    let blocks0 = text_blocks(&ws, cx).len();
    full_return_press(&ws, cx, (1440., 900.));
    let (plain1, _, _) = note_snapshot(&ws, cx);
    assert_eq!(
        plain1, plain0,
        "the popup's Return left the note text alone"
    );
    assert_eq!(
        text_blocks(&ws, cx).len(),
        blocks0,
        "no paragraph split behind the popup"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        text,
        "the linked words still read as written"
    );
    let menu_closed = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .menu
            .is_none()
    });
    assert!(menu_closed, "the popup closed on Return");
}

/// Esc held down in Find closes it once and never acts on the note behind it.
#[gpui::test]
fn held_escape_in_find_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.find_in_doc(false, window, cx));
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("parking");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (plain0, gen0, bytes0) = note_snapshot(&ws, cx);
    full_key_press(
        &ws,
        cx,
        (1440., 900.),
        gpui::Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: "escape".into(),
            key_char: None,
        },
    );
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(plain1, plain0, "Find's Esc left the note text alone");
    assert_eq!(gen1, gen0, "Find's Esc made no edit step");
    assert_eq!(bytes1, bytes0, "the file is byte for byte the same");
    let editor_focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .focus
                .is_focused(window)
        })
    });
    assert!(
        editor_focused,
        "setup: closing Find hands the keys to the note"
    );
}

/// Filing a voice note into the open note reloads it from inside a click or a key handler, with this
/// window on GPUI's stack: it must not read that window again ("already on the stack", then RefCell
/// panics, and the app froze).
#[gpui::test]
fn refreshing_the_open_note_inside_an_update_does_not_re_enter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|_window, cx| {
        ws.update(cx, |w, cx| {
            w.unsaved = false;
            assert!(w.current.is_some());
            assert!(w.refresh_external(None, cx));
        })
    });
}

/// A window coming forward catches up with an external edit even when the OS event stream missed
/// it; the stat stamp keeps an unchanged note from being read again on every focus.
#[gpui::test]
fn a_focus_refresh_reads_the_open_note_only_when_its_stamp_moves(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let (path, blocks_before) = ws.read_with(cx, |w, cx| {
        let id = w.current.clone().expect("the note is open");
        let path = w
            .store
            .file_path(&w.store.key(&id))
            .expect("the note's file");
        let blocks = w
            .editor
            .as_ref()
            .expect("the editor")
            .read(cx)
            .core
            .doc
            .blocks
            .len();
        (path, blocks)
    });
    // The first focus records the stamp; a second one, with the file untouched, reads nothing.
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    // Another program edits the file while the watcher is silent: the next focus takes it in.
    let mut edited = std::fs::read_to_string(&path).expect("the note");
    edited.push_str("\nAn outside paragraph.\n");
    std::fs::write(&path, edited).expect("written by another program");
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.core.doc.blocks.len() > blocks_before,
            "the editor shows the outside paragraph"
        );
    });
}

/// Backspace at the start of a first paragraph with a highlight and comments leaves it out of the
/// title (with that setting on), where no mark would find its words. Deleting the paragraph and
/// Undo bring the text back, and its marks with it: the annotations of a byte-identical text sit
/// where they sat, however the edit got there.
#[gpui::test]
fn undo_after_deleting_a_marked_paragraph_brings_the_marks_back(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    // a highlight on some words and a margin note of the author's on others
    select_words(
        &ws,
        cx,
        "everyone pays for parking whether or not they drive",
    );
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    select_words(&ws, cx, "folklore, copied from one city");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("mine", cx));
        w.reader_note_submit(cx);
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    let (before, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    let shape_before = shape;
    assert_eq!(shape.0, 1, "a highlight");
    assert_eq!(shape.2, 0, "none detached");
    assert!(
        shape.1 >= 3,
        "a note and a Delu card on each paragraph: {shape:?}"
    );
    let quotes_before = quotes_of(&ws, cx);

    // the caret at the start of the first paragraph, and the real Backspace
    let end = ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(Pos::new(b.id, b.text.text.len())));
            });
            let end = first.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(end.block, 0));
            end
        })
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, note_markdown),
        before,
        "the marked paragraph stays out of the title"
    );
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            e.core.sel = Selection {
                anchor: Pos::new(end.block, 0),
                head: end,
            };
        });
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    assert_ne!(
        ws.read_with(cx, note_markdown),
        before,
        "the paragraph goes"
    );

    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    assert!(
        ws.read_with(cx, |w, _| shape_of(w).2) >= 3,
        "the marks on the deleted paragraph wait in the detached list"
    );
    cx.dispatch_action(crate::editor::keymap::Undo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let (after, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    assert_eq!(after, before, "Undo brings the text back byte for byte");
    assert_eq!(
        shape, shape_before,
        "and the highlight and the note with it"
    );

    // Redo and Undo again: the round trip holds
    cx.dispatch_action(crate::editor::keymap::Redo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    cx.dispatch_action(crate::editor::keymap::Undo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let (after, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    assert_eq!(after, before);
    assert_eq!(shape, shape_before, "after Redo and Undo again");
    assert_eq!(
        quotes_of(&ws, cx),
        quotes_before,
        "every note on the words it was on"
    );
}

/// Android hardware keyboards send Ctrl, not Cmd (design-notes 11.9): with the app
/// reporting Android, Ctrl+Z undoes and Ctrl+Shift+Z redoes in the editor — the state a
/// touch drag leaves behind (editor view focused, IME down). Desktop keeps its Cmd
/// bindings; blurred, Ctrl+Z is the folders' undo, exactly as Cmd+Z is.
#[gpui::test]
fn android_hardware_ctrl_z_undoes_and_redoes(cx: &mut TestAppContext) {
    cx.set_platform_info(gpui::PlatformInfo {
        os: gpui::OperatingSystem::Android,
        target: gpui::PlatformTarget::Native,
    });
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + gpui::point(gpui::px(2.), gpui::px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3))
        + gpui::point(gpui::px(2.), gpui::px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert!(moved.starts_with("one four"), "the run moved: {moved:?}");
    // The drop left the editor focused: Ctrl+Z is the editor's Undo.
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "Ctrl+Z undoes the move on Android"
    );
    cx.simulate_keystrokes("ctrl-shift-z");
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), moved, "Ctrl+Shift+Z redoes it");
    // Blurred away entirely, the folders own undo as they do for Cmd+Z (the Workspace
    // capture): the document is untouched. The touch-drag state is not this — the drop
    // refocuses the editor view (with the IME down), which the first Ctrl+Z above covers.
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        moved,
        "blurred, Ctrl+Z is the folders' undo, not the document's"
    );
}

/// A burst of keys schedules a save each time. Only the first changes what the shell shows
/// ("saving…"), so only it notifies the Workspace: the top bar and status bar do not render per key.
#[gpui::test]
fn save_scheduling_notifies_the_shell_once_per_burst(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1360., 900.));
    let hits = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = hits.clone();
    cx.update(|_, cx| {
        cx.observe(&ws, move |_, _| seen.set(seen.get() + 1))
            .detach();
    });
    for _ in 0..5 {
        ws.update_in(cx, |w, window, cx| w.schedule_save(window, cx));
    }
    assert_eq!(hits.get(), 1, "one notify for five keys");
    // a save lands: the next key shows "saving…" again
    ws.update(cx, |w, _| {
        w.unsaved = false;
        w.status = super::SaveStatus::Saved;
    });
    ws.update_in(cx, |w, window, cx| w.schedule_save(window, cx));
    assert_eq!(hits.get(), 2);
}

/// P0 (web QA log, entry 21): with 退格键回到标题 on, Backspace at the start of a long first
/// paragraph joined it into the title, and the file name (120 bytes at most) took the title's
/// place on a reload: the rest of the paragraph was in neither the title nor the body. The title
/// keeps every character, saved and loaded back from the disk; only the file name is shortened.
#[gpui::test]
fn backspace_joining_a_long_paragraph_into_the_title_loses_no_text(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let text = include_str!(
        "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (_, body) = delu_doc::markdown::front_matter(text);
    let first = body.split("\n\n").next().expect("a first paragraph").trim();
    let rest = body
        .split("\n\n")
        .nth(1)
        .expect("a second block")
        .trim_start_matches('#')
        .trim();
    assert!(first.chars().count() > 300, "a long first paragraph");
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(b.id));
            });
            e.core.sel = Selection::caret(Pos::new(first.expect("a paragraph"), 0));
        });
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    // what the editor holds, and what a fresh library read of the folder holds
    let (shown, dir) = ws.read_with(cx, |w, cx| {
        let id = w.current.clone().expect("open");
        let dir = w
            .store
            .file_path(&w.store.key(&id))
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .expect("a folder");
        let title = w
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .title
            .text
            .clone();
        (title, dir)
    });
    let want = format!("Parking{first}");
    assert_eq!(shown, want, "the editor's title holds the whole paragraph");
    let mut store = delu_doc::store::Store::open_at(dir).expect("reopened");
    let all = store.list();
    assert_eq!(all.len(), 1, "one note");
    let doc = store.load(&all[0].id).expect("loaded");
    assert_eq!(
        doc.title.text, want,
        "after a reload the title still holds every character"
    );
    assert!(
        doc.plain_text().contains(rest),
        "and the body is the rest: {:?}",
        doc.plain_text()
    );
    // the file name is the shortened slug; the whole title is in the file
    let path = store.file_path(&all[0].id).expect("a file");
    let stem = path
        .file_stem()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    assert!(stem.len() <= 120, "a shortened file name: {stem}");
    let on_disk = std::fs::read_to_string(&path).expect("read");
    assert!(on_disk.contains(&want), "the title is in the file");
    assert!(
        on_disk.contains("tags: [cities, housing]"),
        "the properties stay"
    );
}

/// The autosave writes off the window's thread, one save at a time and in the order of the edits: text typed
/// while one is on its way is not written by it, is not marked saved, and goes out in the next.
#[gpui::test]
fn a_background_save_lands_in_order_with_the_edits_typed_meanwhile(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    fn type_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("editor");
            ed.update(cx, |e, _| {
                let mut last = None;
                e.core.doc.for_each_block(|b| {
                    if b.kind.has_text() {
                        last = Some((b.id, b.text.len()));
                    }
                });
                let (id, n) = last.expect("a paragraph");
                e.core.sel = Selection::caret(Pos::new(id, n));
                e.core.insert_text(text);
            });
            w.schedule_save(window, cx);
        });
    }
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    type_text(&ws, cx, "AAA");
    ws.update_in(cx, |w, _window, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    // typed while it is written
    type_text(&ws, cx, "BBB");
    cx.run_until_parked();
    let first = std::fs::read_to_string(&path).expect("read");
    assert!(first.contains("AAA") && !first.contains("BBB"), "{first}");
    ws.read_with(cx, |w, _| {
        assert!(w.autosave.is_none(), "it landed");
        assert!(w.unsaved, "the later edit is not saved yet");
        assert!(w.save_task.is_some(), "and the next save is due");
    });
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let second = std::fs::read_to_string(&path).expect("read");
    assert!(second.contains("AAABBB"), "{second}");
    ws.read_with(cx, |w, _| {
        assert!(!w.unsaved && w.autosave.is_none());
        assert_eq!(w.status, super::SaveStatus::Saved);
    });
    // what the library holds is what the file says: a save from the window again changes nothing
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), second);
}

/// M3: an explicit flush cancels the pending autosave timer, so it cannot fire later
/// (against whatever note is open then). Restores the cancel F10's flush split dropped.
#[gpui::test]
fn an_explicit_flush_cancels_the_pending_autosave_timer(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text("CCC");
        });
        w.schedule_save(window, cx);
        assert!(w.save_task.is_some(), "the autosave timer is armed");
        assert!(w.flush(cx), "the flush saves");
        assert!(w.save_task.is_none(), "and the timer is cancelled");
    });
    let saved = std::fs::read_to_string(&path).expect("read");
    assert!(saved.contains("CCC"), "{saved}");
}

/// Recovery copies on disk (this test's isolated data dir) whose XML
/// carries `needle`.
pub(super) fn recovery_files_with(needle: &str) -> Vec<std::path::PathBuf> {
    let root = delu_doc::app_dirs::data_dir().join("recovery");
    let mut found = Vec::new();
    let Ok(keys) = std::fs::read_dir(&root) else {
        return found;
    };
    for key in keys.flatten() {
        let Ok(files) = std::fs::read_dir(key.path()) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|x| x == "xml")
                && std::fs::read_to_string(&p).is_ok_and(|s| s.contains(needle))
            {
                found.push(p);
            }
        }
    }
    found
}

/// Type `CCC` (unsaved, autosave timer armed) into the open note of `ws`.
fn type_ccc_unsaved(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    use delu_doc::editor::core::{Pos, Selection};
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text("CCC");
        });
        w.schedule_save(window, cx);
        assert!(w.save_task.is_some(), "the autosave timer is armed");
    });
}

/// Pause (window inactive) with a tree write on its way (round-2 review
/// Q3): no synchronous settle at pause (that could block behind a batch
/// lock), a recovery copy is written at once without the lock, and the
/// landed waiter flushes as soon as the write lands; the landed normal
/// save discards the recovery copy. The observer body is exercised
/// through `flush_on_window_inactive` — the test platform cannot be
/// deactivated from this crate.
#[gpui::test]
fn window_inactive_with_a_tree_write_pending_recovers_then_flushes_when_landed(
    cx: &mut TestAppContext,
) {
    use crate::tree_writes::{PendingRename, TreeWrite};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    type_ccc_unsaved(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        let (id, title) = {
            let cur = w.current.clone().expect("open");
            let t = w
                .entries
                .iter()
                .find(|e| e.id == cur)
                .map(|e| e.title.clone())
                .unwrap_or_default();
            (cur, t)
        };
        w.queue_tree_write(
            TreeWrite::Rename(PendingRename {
                id,
                title,
                gesture: None,
                top: None,
            }),
            cx,
        );
        assert!(
            w.tree_writes_pending(),
            "the rename write is on its way at pause"
        );
        w.flush_on_window_inactive(window, cx);
        assert!(
            w.unsaved,
            "pause did not settle synchronously behind the pending write"
        );
        assert!(
            !recovery_files_with("CCC").is_empty(),
            "the recovery copy was written at once, without the lock"
        );
    });
    cx.run_until_parked();
    let saved = std::fs::read_to_string(&path).expect("read");
    assert!(saved.contains("CCC"), "landed flush saved: {saved}");
    assert!(
        recovery_files_with("CCC").is_empty(),
        "the landed normal save discarded its recovery copy"
    );
}

/// Pause while a file task (folder import / many-delete batch) is busy:
/// the recovery copy is written at once and pause does not block; when
/// the batch guard drops, the landed waiter flushes and discards the
/// recovery copy. Dying while busy is covered at the store level
/// (`recovery_written_under_the_batch_lock_comes_back_and_never_overwrites`
/// in delu-doc): the copy written here is the one that comes back.
#[gpui::test]
fn window_inactive_while_a_file_task_is_busy_recovers_without_blocking(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    type_ccc_unsaved(&ws, cx);
    let guard = ws.update_in(cx, |w, window, cx| {
        let guard = w
            .store
            .begin_file_task()
            .expect("no file task is running yet");
        assert!(w.store.file_task_busy());
        w.flush_on_window_inactive(window, cx);
        assert!(
            w.unsaved,
            "pause returned without waiting for the busy batch"
        );
        guard
    });
    assert!(
        !recovery_files_with("CCC").is_empty(),
        "the recovery copy was written at once while busy"
    );
    drop(guard);
    cx.run_until_parked();
    let still = ws.read_with(cx, |w, _| w.unsaved);
    assert!(!still, "the landed waiter flushed when the batch ended");
    let saved = std::fs::read_to_string(&path).expect("read");
    assert!(saved.contains("CCC"), "landed flush saved: {saved}");
    assert!(
        recovery_files_with("CCC").is_empty(),
        "the landed normal save discarded its recovery copy"
    );
}

/// Two windows on one note (#488): the first has a background save on its way holding the text so far, types
/// more (which the second shows), and the second saves that before the first one's write is made. The older
/// text must not be written over the newer, neither window may read as saved while the disk is stale, and
/// quitting then loses nothing.
#[gpui::test]
async fn a_background_save_never_writes_older_text_over_a_sibling_windows_newer_save(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    let (a, cx) = open_with_note(cx);
    draw(cx, &a, (1360., 900.));
    let id = a.read_with(cx, |w, _| w.current.clone().expect("open"));
    let path = a.read_with(cx, |w, _| {
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    // the second window, on the same note
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    let type_text = |cx: &mut VisualTestContext, text: &str| {
        a.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("editor");
            ed.update(cx, |e, _| {
                let mut last = None;
                e.core.doc.for_each_block(|b| {
                    if b.kind.has_text() {
                        last = Some((b.id, b.text.len()));
                    }
                });
                let (id, n) = last.expect("a paragraph");
                e.core.sel = Selection::caret(Pos::new(id, n));
                e.core.insert_text(text);
            });
            w.schedule_save(window, cx);
            w.sync_document(window, cx);
        });
    };
    type_text(cx, "AAA");
    a.update_in(cx, |w, _window, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    // typed while it is on its way, and shown in the second window
    type_text(cx, "BBB");
    // the second window saves it first
    b.update(cx, |w, _window, cx| {
        assert!(w.unsaved, "the second window holds the edit");
        assert!(w.flush(cx));
    })
    .expect("flushed");
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "the second window wrote it"
    );
    a.read_with(cx, |w, _| {
        assert!(
            w.unsaved,
            "a window whose own save is on its way is not made clean by a sibling's"
        );
    });
    cx.run_until_parked();
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(
        text.contains("AAABBB"),
        "the older text was written over the newer: {text}"
    );
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "still the newer text"
    );
    a.read_with(cx, |w, _| {
        assert!(!w.unsaved && w.autosave.is_none(), "settled");
        assert_eq!(w.status, super::SaveStatus::Saved);
    });
    // quitting writes nothing older either
    a.update(cx, |w, cx| assert!(w.flush(cx)));
    b.update(cx, |w, _window, cx| assert!(w.flush(cx)))
        .expect("flushed");
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "after both windows closed their saves"
    );
}

/// Typing in a paragraph leaves the outline, the heading numbers and the cursor units as they were; a heading
/// edit or a new block moves them (`catalogue::structure_key`).
#[gpui::test]
fn typing_in_a_paragraph_keeps_the_structure_and_a_heading_edit_moves_it(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n## Quota\n\nCities copy the quota.\n\nSecond one.\n",
    );
    draw(cx, &ws, (1360., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("editor"));
    let gen_of = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.struct_gen());
    let before = gen_of(cx);
    let at = |cx: &mut VisualTestContext, heading: bool| {
        ed.update(cx, |e, cx| {
            let mut pick = None;
            e.core.doc.for_each_block(|b| {
                let is_heading = matches!(b.kind, delu_doc::model::BlockKind::Heading { .. });
                if is_heading == heading {
                    pick = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = pick.expect("a block");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text("x");
            cx.notify();
        });
    };
    at(cx, false);
    draw(cx, &ws, (1360., 900.));
    assert_eq!(gen_of(cx), before, "a paragraph edit keeps the structure");
    at(cx, true);
    draw(cx, &ws, (1360., 900.));
    assert!(gen_of(cx) > before, "a heading edit moves it");
}

/// A Hugo-style note: the author's `title: My Post` is theirs. Joining a long first paragraph
/// into the title keeps every character through a reload (in Delu's own `delu-title:` key, as the
/// file name is cut), leaves `title: My Post` and `date:` as they were, and Undo restores the
/// file's exact bytes.
#[gpui::test]
fn a_long_title_beside_an_authors_title_key_keeps_every_character_and_undoes_exactly(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    let para = "Almost every new building in an American city arrives with a legal quota of parking spaces attached, and the numbers look like engineering, though they are closer to folklore. "
        .repeat(2);
    let para = para.trim();
    let text = format!("---\ntitle: My Post\ndate: 2024-01-01\n---\n\n{para}\n\nSecond block.\n");
    let (ws, cx) = open_with_text(cx, &text);
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    let path_now = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let id = w.current.clone().expect("open");
            w.store.file_path(&w.store.key(&id)).expect("a file")
        })
    };
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..8 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
        }
    };
    assert_eq!(
        std::fs::read_to_string(path_now(&ws, cx)).expect("read"),
        text,
        "the file as the author wrote it"
    );
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(b.id));
            });
            e.core.sel = Selection::caret(Pos::new(first.expect("a paragraph"), 0));
        });
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    settle(cx);
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    let want = format!("Parking{para}");
    let path = path_now(&ws, cx);
    let dir = path.parent().expect("a folder").to_path_buf();
    let on_disk = std::fs::read_to_string(&path).expect("read");
    assert!(
        on_disk.contains("\ntitle: My Post\n"),
        "the author's key: {on_disk}"
    );
    assert!(on_disk.contains("\ndate: 2024-01-01\n"), "{on_disk}");
    let mut store = delu_doc::store::Store::open_at(dir).expect("reopened");
    let all = store.list();
    assert_eq!(all.len(), 1, "one note");
    let doc = store.load(&all[0].id).expect("loaded");
    assert_eq!(doc.title.text, want, "every character, after a reload");
    drop(store);

    // Undo: the title and the file are as they were, byte for byte
    cx.dispatch_action(crate::editor::keymap::Undo);
    settle(cx);
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(path_now(&ws, cx)).expect("read"),
        text,
        "Undo restores the exact bytes"
    );
}

/// QA 48 C12: the margin card's earlier note is drawn with its date when the library's file has
/// one (the bundled fixture had lost it; the browser keeps a saved copy across builds, which the
/// sample refresh in web.rs replaces). The drawn source line is asserted, not the lookup.
#[gpui::test]
fn a_dated_margin_source_is_drawn_with_its_date(cx: &mut TestAppContext) {
    let note = "# In defence of boring software\n\nPick the dull tool and keep it for ten years.\n";
    let annotation = r#"{"type":"created","event_id":"ev1","at":1,"annotation":{"id":"01QA48CARD00000000000000001","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{"exact":"Pick the dull tool and keep it for ten years.","prefix":"","suffix":"","start":36,"end":85},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{"note_id":"01QA48SRC","block_id":"b1","quote":"I kept the tool for six weeks."}]}}"#;
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            format!("---\ndelu-id: 01QA48SELF\n---\n{note}"),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\ndelu-id: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n"
                .to_owned(),
        ),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{annotation}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("margin-source-dated").is_some(),
        "the card's earlier note is drawn with its date"
    );
}

/// A refused file is in the snapshot the rows read, the sidebar and the phone library draw
/// with it, its row opens the explanation rather than a document, and its bytes never move.
#[gpui::test]
fn a_refused_file_is_badged_and_opens_the_explanation(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            (
                "Parking.md",
                b"# Parking\n\nCities copy the same parking quota.\n",
            ),
            ("Essays/Draft.md", &utf16("# Draft\n")),
        ],
        true,
    );
    let (path, before) = ws.read_with(cx, |w, _| {
        assert_eq!(w.refused.len(), 1, "{:?}", w.refused);
        assert_eq!(w.refused[0].rel, "Essays/Draft.md");
        let p = w.refused[0].path.clone();
        let bytes = std::fs::read(&p).expect("the refused file");
        (p, bytes)
    });
    assert_eq!(before, utf16("# Draft\n"));
    // The desktop tree draws with the group in it (§2), and its click opens the dialog.
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("refused-row").is_some(),
        "the refused row is drawn"
    );
    ws.update_in(cx, |w, _window, cx| {
        let current = w.current.clone();
        w.open_refused(&path, cx);
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
        // §4.2: the page behind it does not change.
        assert_eq!(w.current, current);
    });
    // The dialog draws over the page without a GPUI debug assert, then closes back to it.
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.close_refused(cx);
        assert!(w.refused_dialog.is_none());
    });
    // The phone's library draws too, with the group at the end of its list. The layout must be
    // Compact before the view changes: at a wider one `shell_home` reopens a note on the next
    // frame, and the phone library is never drawn.
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.view = View::Default;
        w.mobile.drawer = false;
        // A sidebar open in a narrow window widens it (`render_root`): the phone's library has none.
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("refused-row").is_some(),
        "the phone row is drawn"
    );
    assert!(
        cx.debug_bounds("refused-sentence").is_some(),
        "the phone's sentence is drawn"
    );
    assert_eq!(std::fs::read(&path).expect("still there"), before);
    assert_eq!(
        delu_doc::not_utf8::NOT_UTF8_LABEL,
        "Not UTF-8. Left untouched."
    );
    // Owner decision 3: the folder's own page shows the group too.
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays")
            .map(|e| e.id.clone())
            .expect("the folder is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&folder, window, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("folder-refusals").is_some(),
        "the folder page shows the group"
    );
    assert_eq!(std::fs::read(&path).expect("still there"), before);
}

/// The notice is one toast per file per window session, and one toast for a batch (§3).
#[gpui::test]
fn the_notice_is_shown_once_per_file(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        true,
    );
    let count = |cx: &mut TestAppContext| {
        let shown = cx.update(crate::design::toast::titles);
        shown
            .iter()
            .filter(|t| *t == delu_doc::not_utf8::NOT_UTF8_LABEL)
            .count()
    };
    assert_eq!(count(cx), 1, "the first list announces it");
    // A second list with the same file says nothing new.
    ws.update(cx, |w, cx| {
        w.entries.set(w.store.list());
        w.sort();
        w.refresh_refusals(cx);
    });
    cx.run_until_parked();
    assert_eq!(count(cx), 1);
    // A second refused file is a second announcement.
    let dir = ws.read_with(cx, |w, _| w.refused[0].path.parent().unwrap().to_path_buf());
    std::fs::create_dir_all(dir.join("Letters")).expect("folder");
    std::fs::write(dir.join("Letters/Old.md"), utf16("Old")).expect("second refusal");
    ws.update(cx, |w, cx| {
        w.entries.set(w.store.list());
        w.sort();
        w.refresh_refusals(cx);
    });
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.refused.len()), 2);
    assert_eq!(count(cx), 2);
}

/// Opening a refused id (a stale wikilink, a kept row) lands on the explanation, not the
/// editor; the open note stays.
#[gpui::test]
fn try_open_on_a_refused_note_does_not_open_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        false,
    );
    let (id, path, before, current) = ws.read_with(cx, |w, _| {
        let f = &w.refused[0];
        (
            f.id.clone(),
            f.path.clone(),
            std::fs::read(&f.path).unwrap(),
            w.current.clone(),
        )
    });
    let opened = ws.update_in(cx, |w, window, cx| w.try_open(&id, window, cx));
    assert!(!opened);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current, current, "nothing was opened instead");
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
    });
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// A note open while its file turns non-UTF-8: read-only, the unsaved text in 版本历史, and
/// no save — ⌘S or otherwise — writes over the other program's bytes.
#[gpui::test]
fn an_open_note_that_turns_utf16_goes_read_only(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[(
            "Parking.md",
            b"# Parking\n\nCities copy the same parking quota.\n",
        )],
        true,
    );
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| assert!(w.unsaved, "a change is pending"));
    let path = ws.read_with(cx, |w, _| {
        w.current
            .as_deref()
            .and_then(|id| w.store.file_path(&w.store.key(id)))
            .expect("the open note's file")
    });
    let bytes = utf16("Parking");
    std::fs::write(&path, &bytes).expect("another program wrote it");
    // Even a save asked for now (`flush`) refuses: nothing is written.
    assert!(ws.update(cx, |w, cx| w.flush(cx)));
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(ed.read_only && ed.locked, "the editor is read only");
        assert!(!w.unsaved, "the buffer is parked, not pending");
        let id = w.current.clone().unwrap();
        let versions = w
            .store
            .with(Some(&w.store.key(&id)), |s| Ok(s.versions(&id)))
            .unwrap();
        assert!(!versions.is_empty(), "the unsaved text is in 版本历史");
        assert!(w.refused.iter().any(|f| f.id == id));
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "the file is untouched"
    );
    // The watcher's look lands on the same place, and says so once.
    let settled = ws.update(cx, |w, cx| w.refresh_external(None, cx));
    assert!(!settled);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let shown = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        shown
            .iter()
            .any(|t| t == delu_doc::not_utf8::NOT_UTF8_LABEL),
        "{shown:?}"
    );
}

/// The same open note refused a second time in one session still parks its unsaved tail:
/// the once-per-session toast is not a once-per-session rescue (A07-01).
#[gpui::test]
fn a_second_non_utf8_refusal_still_parks_the_unsaved_tail(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    const ORIGINAL: &[u8] = b"# Parking\n\nCities copy the same parking quota.\n";
    let (ws, cx) = open_bytes_with(cx, &[("Parking.md", ORIGINAL)], true);
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| assert!(w.unsaved, "a change is pending"));
    let path = ws.read_with(cx, |w, _| {
        w.current
            .as_deref()
            .and_then(|id| w.store.file_path(&w.store.key(id)))
            .expect("the open note's file")
    });
    let first_bytes = utf16("Parking");
    std::fs::write(&path, &first_bytes).expect("another program wrote it");
    assert!(ws.update(cx, |w, cx| w.flush(cx)));
    ws.read_with(cx, |w, _| {
        assert!(!w.unsaved, "the first refusal parked the tail")
    });
    // Converted back to UTF-8: the note unlocks, though its path stays announced.
    std::fs::write(&path, ORIGINAL).expect("converted back");
    assert!(ws.update(cx, |w, cx| w.refresh_external(None, cx)));
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(!ed.locked && !ed.read_only, "the note is editable again");
    });
    // Type again, then the file turns non-UTF-8 a second time.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text("secondtail");
        });
        w.unsaved = true;
        w.schedule_save(window, cx);
    });
    let second_bytes = utf16("# Parking again\n");
    std::fs::write(&path, &second_bytes).expect("another program wrote it again");
    assert!(ws.update(cx, |w, cx| w.flush(cx)));
    ws.read_with(cx, |w, cx| {
        assert!(!w.unsaved, "the second refusal parked the tail too");
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(ed.read_only && ed.locked, "the editor is read only again");
        let id = w.current.clone().expect("the open note");
        let versions = w.store.versions(&w.store.key(&id));
        let newest = versions.first().expect("a kept version");
        let text = w
            .store
            .version_document(&w.store.key(&id), &newest.name)
            .expect("the kept version")
            .plain_text();
        assert!(
            text.contains("secondtail"),
            "the unsaved tail is in version history: {text:?}"
        );
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        second_bytes,
        "the file is untouched"
    );
}

/// The library's look finds the open note is not text before the editor has locked, and by the
/// time of the save it reads again (another program wrote it twice). The words typed meanwhile
/// are in version history and on screen, and the file is the other program's.
#[gpui::test]
fn words_typed_into_a_file_that_stopped_being_text_are_kept(cx: &mut TestAppContext) {
    const ORIGINAL: &[u8] = b"# Parking\n\nCities copy the same parking quota.\n";
    const THEIRS: &[u8] = b"# Parking\n\nAnother program wrote this.\n";
    let (ws, cx) = open_bytes_with(cx, &[("Parking.md", ORIGINAL)], true);
    select_words(&ws, cx, "parking quota.");
    cx.simulate_input("parking quota from the ferry town.");
    cx.run_until_parked();
    let path = ws.read_with(cx, |w, _| {
        assert!(w.unsaved, "the words are not in the file yet");
        w.current
            .as_deref()
            .and_then(|id| w.store.file_path(&w.store.key(id)))
            .expect("the open note's file")
    });
    std::fs::write(&path, utf16("Parking")).expect("another program wrote it");
    ws.update(cx, |w, cx| {
        let keys = w
            .store
            .top_keys_dirs()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert!(w.relist(keys, cx), "the folder is listed again");
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let id = w.current.as_ref();
        assert!(
            w.refused.iter().any(|f| Some(&f.id) == id),
            "the list found the open note is not text"
        );
        assert!(w.unsaved, "and the save has not run");
    });
    std::fs::write(&path, THEIRS).expect("another program wrote it again");
    ws.update(cx, |w, cx| w.flush(cx));
    assert_eq!(
        std::fs::read(&path).expect("the file"),
        THEIRS,
        "the file is never written over"
    );
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(ed.core.doc.plain_text().contains("from the ferry town"));
        let id = w.current.clone().expect("the open note");
        let versions = w.store.versions(&w.store.key(&id));
        let newest = versions.first().expect("a kept version");
        let kept = w
            .store
            .version_document(&w.store.key(&id), &newest.name)
            .expect("the kept version")
            .plain_text();
        assert!(
            kept.contains("from the ferry town"),
            "the typed words are in version history: {kept:?}"
        );
    });
}

/// The four effects have a Playful path and an instant one; these tests take the
/// Playful path. Another test running beside this one may leave the process-wide
/// level elsewhere, so each sets it here.
fn effect_test_playful() {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
}

/// W2 "A caret that lands": a jump over a line glides on the frozen clock, from
/// where the caret was through a point between, and lands exactly with no
/// overlay left. The pure start/middle/end and Gentle/Off cases are in
/// `editor::effects`; here the real editor paints it.
#[gpui::test]
fn writing_surface_a_caret_jump_glides_and_lands(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    let (near, far) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let ids: Vec<_> = e.core.units().iter().map(|u| u.id).collect();
        (ids[1], ids[5])
    });
    // The caret on the first paragraph, placed without a jump of its own.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                delu_doc::editor::core::Selection::caret(delu_doc::editor::core::Pos::new(near, 0));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| e.scroll_to_block(far, cx));
    });
    draw(cx, &ws, (1360., 900.));
    let start = cx
        .debug_bounds("caret-glide")
        .expect("the caret starts at the paragraph it left");
    motion::freeze(Some(motion::CARET_GLIDE / 2));
    draw(cx, &ws, (1360., 900.));
    let mid = cx
        .debug_bounds("caret-glide")
        .expect("the caret is on its way");
    assert!(
        mid.origin.y > start.origin.y && mid.origin.y < start.origin.y + px(400.),
        "the glide travels down the page: {start:?} -> {mid:?}"
    );
    motion::freeze(Some(motion::CARET_GLIDE + Duration::from_millis(20)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("caret-glide").is_none(),
        "the glide is over and the exact caret is drawn"
    );
    motion::freeze(None);
}

/// W3 "Paragraph fog": turning it on draws the paper veil over the rest of the
/// page; off (on the settled clock) removes it at once and leaves no overlay.
#[gpui::test]
fn writing_surface_paragraph_fog_draws_outside_the_caret_and_off_clears_it(
    cx: &mut TestAppContext,
) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("paragraph-fog").is_some(),
        "the page outside the paragraph carries the paper fog"
    );
    // Let the 240 ms crossfade settle, then turn it off: the fog is gone at once.
    motion::freeze(Some(Duration::from_millis(300)));
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("paragraph-fog").is_none(),
        "Off is the instant state: no fog at all"
    );
    motion::freeze(None);
}

/// W3's veils in the last frame: paper at the fog's alpha. The page's own paper
/// is drawn at full alpha, so the two never collide.
fn fog_veils(cx: &mut VisualTestContext) -> Vec<gpui::Bounds<gpui::Pixels>> {
    let veil = gpui::solid_background(
        crate::theme::Theme::bg_body().opacity(crate::design::motion::FOG_ALPHA),
    );
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|q| q.background == veil)
            .map(|q| {
                let (o, s) = (q.bounds.origin, q.bounds.size);
                gpui::Bounds::new(
                    point(px(o.x.as_f32() / scale), px(o.y.as_f32() / scale)),
                    size(px(s.width.as_f32() / scale), px(s.height.as_f32() / scale)),
                )
            })
            .collect()
    })
}

/// The page at the note's top, its header shown.
fn top_of_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
    ws.update(cx, |_, cx| cx.notify());
}

/// Render the open note again: its cached view replays the last frame until its
/// entity is notified, and the glyph probe records only glyphs a real paint walks.
fn repaint_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |_, cx| cx.notify());
        }
    });
}

/// W3: the title is the header row, not a body block, so no veil covers its
/// glyphs (design/motion.md, "W3 Paragraph fog": the veil lies over "the blocks
/// outside the caret's paragraph"). Its placeholder and chips ride in the same
/// row and are clear with it.
fn assert_title_full_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    // The probe's tag is the block id, and the title's is 0, the tag every
    // text element without one gets back: keep the glyphs inside the title's
    // own line (the page's foot text is painted untagged).
    let title_at = ws
        .read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.cache
                .borrow()
                .get(&delu_doc::editor::core::TITLE)
                .map(|l| l.bounds)
        })
        .expect("the title is laid out");
    repaint_note(ws, cx);
    // Not `painted_glyphs_at`: its per-index map keeps one glyph per byte index,
    // and the page's untagged foot text paints over the title's indices after it.
    gpui::start_glyph_probe();
    draw(cx, ws, size);
    let glyphs: Vec<(usize, gpui::Bounds<gpui::Pixels>)> = gpui::take_glyph_probe()
        .into_iter()
        .filter(|(tag, _, _, _, index, ..)| {
            *tag == delu_doc::editor::core::TITLE.0 && *index != usize::MAX
        })
        .map(|(_, _, _, _, index, origin, advance, line_height, ..)| {
            (
                index,
                gpui::Bounds::new(origin, gpui::size(advance, line_height)),
            )
        })
        .filter(|(_, at)| overlap(&title_at, at))
        .collect();
    assert!(!glyphs.is_empty(), "the title's glyphs are painted");
    let veils = fog_veils(cx);
    for (index, at) in &glyphs {
        assert!(
            !veils.iter().any(|v| overlap(v, at)),
            "the title's glyph {index} at {at:?} is under the fog"
        );
    }
}

/// W3: a body block outside the caret's paragraph still recedes into paper.
fn assert_body_fogged(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) {
    repaint_note(ws, cx);
    let glyphs = painted_glyphs_at(ws, cx, block, size);
    assert!(!glyphs.is_empty(), "the paragraph's glyphs are painted");
    let veils = fog_veils(cx);
    assert!(
        glyphs
            .iter()
            .any(|(_, at)| veils.iter().any(|v| overlap(v, at))),
        "the paragraph outside the caret's keeps the paper fog"
    );
}

/// W3 "Paragraph fog": the veil is over body blocks only. With the caret writing
/// a paragraph below the header, the title's glyphs stay at full ink through the
/// settled veil and at Gentle, which jumps to the same state.
#[gpui::test]
fn writing_surface_paragraph_fog_leaves_the_title_at_full_ink(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use delu_doc::editor::core::{Pos, Selection};
    use std::time::Duration;
    const SIZE: (f32, f32) = (1360., 1000.);
    let (ws, cx) = open_with_text(cx, &long_note());
    // The note's own opening fade is over first: at full opacity the veil's
    // paper is exactly the fog's colour, which is how the test finds it.
    crate::clock::advance(Duration::from_millis(200));
    draw(cx, &ws, SIZE);
    // Start from no fog at all, then light it under the frozen clock: the
    // crossfade's start lands after the freeze and settles on demand.
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(Duration::ZERO));
    let (caret, fogged) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let units = e.core.units();
        (
            units.get(3).expect("a body paragraph").id,
            units.get(2).expect("a body paragraph").id,
        )
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(caret, 0));
            e.changed(window, cx);
        });
    });
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, SIZE);
    // Playful: settle the 240 ms crossfade with the caret already in the body.
    motion::freeze(Some(motion::FOG_FADE + Duration::from_millis(16)));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    // The caret's reveal may have moved the page; the header is what is read here.
    top_of_note(&ws, cx);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    // Gentle jumps to the same state: the title is still not part of the veil.
    motion::set_test_level(Some(motion::Level::Gentle));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    motion::freeze(None);
}

/// W3 "Paragraph fog": with the caret in the title itself, the title is at full
/// ink and the body still fogs. The title being lit must not be what keeps the
/// veil off it.
#[gpui::test]
fn writing_surface_paragraph_fog_leaves_the_title_at_full_ink_from_the_title(
    cx: &mut TestAppContext,
) {
    effect_test_playful();
    use crate::design::motion;
    use delu_doc::editor::core::{Pos, Selection, TITLE};
    use std::time::Duration;
    const SIZE: (f32, f32) = (1360., 1000.);
    let (ws, cx) = open_with_text(cx, &long_note());
    crate::clock::advance(Duration::from_millis(200));
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(Duration::ZERO));
    let fogged = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core.units().get(2).expect("a body paragraph").id
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(TITLE, 0));
            e.changed(window, cx);
        });
    });
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(motion::FOG_FADE + Duration::from_millis(16)));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    top_of_note(&ws, cx);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    motion::freeze(None);
}

/// W5 "The typographer's blink": after a pause the mono hint appears beside the
/// substituted em dash, and after its 700 ms it is gone.
#[gpui::test]
fn writing_surface_the_typographers_hint_waits_then_shows_and_goes(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use gpui::EntityInputHandler as _;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    // The caret goes to the end of the body paragraph: an opening quote in the
    // title would have text after it, and the hint never appears mid-word.
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = delu_doc::editor::core::Selection::caret(
                delu_doc::editor::core::Pos::new(block, end),
            );
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(None, "He said --", window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    let text = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        e.core
            .text_of(e.core.sel.head.block)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    assert!(
        text.ends_with('\u{2014}'),
        "the dashes became an em dash: {text:?}"
    );
    assert!(
        cx.debug_bounds("typography-hint").is_none(),
        "no hint before the writer pauses"
    );
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    motion::freeze(Some(motion::MICRO));
    // One frame may still be the one the timer landed after; the next draws the hint.
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let probe = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.read(cx).typography_probe()
    });
    assert!(
        cx.debug_bounds("typography-hint").is_some(),
        "the pause passed: the hint is beside the glyph; probe {probe:?}"
    );
    motion::freeze(Some(motion::HINT + Duration::from_millis(20)));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("typography-hint").is_none(),
        "the hint has had its 700 ms and is gone"
    );
    motion::freeze(None);
}

/// QA 59: a composition the IME finishes without a text edit is committed text, and the smart
/// punctuation runs on it then — Gboard's "..." stayed three dots. The commit also opens no undo
/// step that does nothing: one Undo is one visible change, and Redo puts the glyph back.
#[gpui::test]
fn writing_surface_a_finalised_composition_runs_the_shortcuts(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
            e.replace_text_in_range(None, "He said ", window, cx);
            // Gboard composes the three dots: they are in the document and marked. The IME
            // finishes by clearing the composition, with no text edit.
            e.replace_and_mark_text_in_range(None, "...", None, window, cx);
            e.unmark_text(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    let read = |cx: &mut VisualTestContext| -> String {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.read(cx)
                .core
                .text_of(block)
                .map(|t| t.text.clone())
                .unwrap_or_default()
        })
    };
    let after_commit = read(cx);
    assert_eq!(
        after_commit, "A paragraph.He said \u{2026}",
        "the committed composition took the ellipsis"
    );
    // One tap, one visible change: the substitution's step first (the typed dots come back)...
    cx.dispatch_action(crate::editor::keymap::Undo);
    let one = read(cx);
    assert_eq!(
        one, "A paragraph.He said ...",
        "one Undo restores the typed dots"
    );
    // ...then the run that led to it; the commit left no step of its own.
    cx.dispatch_action(crate::editor::keymap::Undo);
    let two = read(cx);
    assert_eq!(two, "A paragraph.", "the next Undo takes the whole run");
    // Redo is the mirror: the typed run, then the glyph.
    cx.dispatch_action(crate::editor::keymap::Redo);
    let back = read(cx);
    assert_eq!(back, one, "the first Redo restores the typed dots");
    cx.dispatch_action(crate::editor::keymap::Redo);
    let again = read(cx);
    assert_eq!(
        again, after_commit,
        "the next Redo restores the glyph, not the dots"
    );
}

/// Android-sweep F3b companion: on the Android IME path every letter arrives as
/// its own commit (no compose span), and the platform layer infers the marked
/// word and sends whole-word `replace_and_mark` calls. The plain replaces after
/// it must end or shrink that mark — a space commits the word and inserts after
/// it, a backspace deletes one letter — never replacing the whole word.
#[gpui::test]
fn writing_surface_an_inferred_mark_ends_on_space_and_shrinks_on_backspace(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    let read = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            let e = ed.read(cx);
            (
                e.core
                    .text_of(block)
                    .map(|t| t.text.clone())
                    .unwrap_or_default(),
                e.marked.clone(),
            )
        })
    };
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
            // Commit-per-letter typing, inferred as whole-word marks.
            e.replace_and_mark_text_in_range(Some(end..end), "h", Some(1..1), window, cx);
            e.replace_and_mark_text_in_range(Some(end..end + 1), "ho", Some(2..2), window, cx);
            e.replace_and_mark_text_in_range(Some(end..end + 2), "hou", Some(3..3), window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(text, "A paragraph.hou", "the word so far: {text:?}");
    assert_eq!(
        marked,
        Some((block, end..end + 3)),
        "the typed word is marked"
    );
    // Backspace arrives as a plain replace deleting the marked range's last letter.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(Some(end + 2..end + 3), "", window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(text, "A paragraph.ho", "one letter deleted: {text:?}");
    assert_eq!(
        marked,
        Some((block, end..end + 2)),
        "the mark shrinks with the word"
    );
    // Space commits the word and inserts after it; the word survives.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(Some(end + 2..end + 2), " ", window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(text, "A paragraph.ho ", "the word commits intact: {text:?}");
    assert_eq!(marked, None, "the mark is gone once the word commits");
}

/// Round-7 review blocker 2, editor level (the seed-22 shape): typing `s`
/// into "zzz juniper" at caret 3 marks the word-so-far; the following space
/// diffs one place late (the existing space is consumed by the prefix), so
/// it lands as a plain replace after the mark and the mark survives; the
/// next letter's whole-word `replace_and_mark` carries the machine range
/// (5..5). The editor must apply that range, not its stale live mark —
/// replacing the mark gave "c  juniper" and ate the typed word.
#[gpui::test]
fn a_machine_range_wins_over_a_stale_live_mark(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nzzz juniper\n");
    draw(cx, &ws, (1360., 900.));
    let block = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.read(cx).core.units().last().expect("the body").id
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, 3));
            e.changed(window, cx);
            e.replace_and_mark_text_in_range(Some(0..3), "zzzs", Some(4..4), window, cx);
            e.replace_text_in_range(Some(5..5), " ", window, cx);
            e.replace_and_mark_text_in_range(Some(5..5), "c", Some(1..1), window, cx);
        });
    });
    let (text, marked, caret) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        (
            e.core
                .text_of(block)
                .map(|t| t.text.clone())
                .unwrap_or_default(),
            e.marked.clone(),
            e.core.sel.head.offset,
        )
    });
    assert_eq!(text, "zzzs c juniper", "the machine range lands: {text:?}");
    assert_eq!(marked, Some((block, 5..6)), "the mark follows the range");
    assert_eq!(caret, 6, "the caret sits after the applied letter");
}

/// Gboard's autocorrect arrives as deleteSurroundingText + commitText; when the two
/// deliveries coalesce (recorded on an Android phone, 15 Dec 2026) the diff against the
/// uncorrected word lands inside the marked word: "tommorow" -> "tomorrow " diffs to
/// replacing "morow" with "orrow ". Typing that diff over the whole marked word lost
/// its first letters ("orrow"); the splice must land at its own range instead.
#[gpui::test]
fn a_coalesced_autocorrect_diff_splices_inside_the_marked_word(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    let read = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            let e = ed.read(cx);
            (
                e.core
                    .text_of(block)
                    .map(|t| t.text.clone())
                    .unwrap_or_default(),
                e.marked.clone(),
            )
        })
    };
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
            e.replace_and_mark_text_in_range(Some(end..end), "tommorow", Some(8..8), window, cx);
        });
    });
    // The coalesced correction: diff inside the marked word, not over it.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(Some(end + 3..end + 8), "orrow ", window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(
        text, "A paragraph.tomorrow ",
        "the correction lands whole: {text:?}"
    );
    assert_eq!(
        marked, None,
        "the correction commits the word: no mark survives for the next letter to replace over"
    );
    // The next letter starts a fresh mark at its own range, not over the word.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(Some(end + 9..end + 9), "b", Some(1..1), window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(
        text, "A paragraph.tomorrow b",
        "the next letter lands after the word: {text:?}"
    );
    assert_eq!(marked, Some((block, end + 9..end + 10)));
}

/// F4: a replace range that strictly contains the mark replaces its whole
/// range, not only the mark (review replay: `x word y`, mark on `word`,
/// replace `0..8` with `NEW` gave `x NEW y`).
#[gpui::test]
fn a_range_containing_the_mark_replaces_the_whole_range(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nx \n");
    draw(cx, &ws, (1360., 900.));
    let block = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        e.core.units().last().expect("the body").id
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, 2));
            e.changed(window, cx);
            e.replace_and_mark_text_in_range(Some(2..2), "word", Some(4..4), window, cx);
            e.replace_text_in_range(Some(0..6), "NEW", window, cx);
        });
    });
    let text = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.read(cx)
            .core
            .text_of(block)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    assert_eq!(
        text, "NEW",
        "the whole containing range is replaced: {text:?}"
    );
}

/// F5: a disjoint plain replace leaves the composition mark in place
/// (shifted when the edit lands before it); the underline survives until a
/// composing delivery re-marks or ends it.
#[gpui::test]
fn a_disjoint_replace_keeps_the_mark(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nx\n");
    draw(cx, &ws, (1360., 900.));
    let block = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        e.core.units().last().expect("the body").id
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, 1));
            e.changed(window, cx);
            e.replace_and_mark_text_in_range(Some(1..1), "tommorow", Some(8..8), window, cx);
            e.replace_text_in_range(Some(0..0), "Zz", window, cx);
        });
    });
    let (text, marked) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        (
            e.core
                .text_of(block)
                .map(|t| t.text.clone())
                .unwrap_or_default(),
            e.marked.clone(),
        )
    });
    assert_eq!(
        text, "Zzxtommorow",
        "the disjoint edit lands at its range: {text:?}"
    );
    assert_eq!(
        marked,
        Some((block, 3..11)),
        "the mark shifts with the edit and survives"
    );
}

/// The same autocorrect as two deliveries (the usual case): deleteSurroundingText
/// removes the marked word, commitText inserts the correction. Recorded companion
/// to the coalesced diff above (Android, 15 Dec 2026).
#[gpui::test]
fn a_delete_then_commit_autocorrect_lands_whole(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    // The trailing space is load-bearing (the word follows it); markdown trims
    // it at a paragraph end, so the fixture carries a letter after the caret.
    let (ws, cx) = open_with_text(cx, "# Parking\n\nwe will x\n");
    draw(cx, &ws, (1360., 900.));
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = 8; // byte offset just after "we will "
        (block, end)
    });
    let read = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            let e = ed.read(cx);
            (
                e.core
                    .text_of(block)
                    .map(|t| t.text.clone())
                    .unwrap_or_default(),
                e.marked.clone(),
            )
        })
    };
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
            // Commit-per-letter "recieve", inferred as a whole-word mark.
            e.replace_and_mark_text_in_range(Some(end..end), "recieve", Some(7..7), window, cx);
        });
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            // deleteSurroundingText(7, 0), then commitText("receive ").
            e.replace_text_in_range(Some(end..end + 7), "", window, cx);
            e.replace_text_in_range(Some(end..end), "receive ", window, cx);
        });
    });
    let (text, marked) = read(cx);
    assert_eq!(
        text, "we will receive x",
        "both deliveries land whole: {text:?}"
    );
    assert_eq!(marked, None, "the committed correction is not marked");
}

/// An InputConnection reset with the keyboard up reported the body paragraph's 281 UTF-16
/// units while the caret was in a 13-unit heading. The old clamp turned that into a full-block
/// delete; a range the editor never reported must leave both text and caret alone.
#[gpui::test]
fn an_ime_delete_past_the_heading_keeps_it(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# N\n\n## Where to look\n\nbody\n");
    draw(cx, &ws, (390., 844.));
    let heading = block_with_text(&ws, cx, "Where to look");
    select_text(&ws, cx, heading, 0, 0);
    draw(cx, &ws, (390., 844.));
    let before = body_text(&ws, cx, heading);
    assert_eq!(before, "Where to look");
    ws.update_in(cx, |w, window, cx| {
        w.editor.clone().expect("the note").update(cx, |e, cx| {
            e.replace_text_in_range(Some(0..281), "", window, cx)
        });
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, heading), before, "the heading is intact");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(e.core.sel.head.block, heading, "the caret stayed put");
        assert_eq!(e.core.sel.head.offset, 0);
    });
}

/// The guard must refuse only ranges past the reported text, not a real select-all delete.
#[gpui::test]
fn select_all_then_delete_still_empties_the_block(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# N\n\n## Where to look\n\nbody\n");
    draw(cx, &ws, (390., 844.));
    let heading = block_with_text(&ws, cx, "Where to look");
    select_text(&ws, cx, heading, 0, 13);
    ws.update_in(cx, |w, window, cx| {
        w.editor.clone().expect("the note").update(cx, |e, cx| {
            e.replace_text_in_range(Some(0..13), "", window, cx)
        });
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, heading),
        "",
        "a real select-all delete lands"
    );
}

/// The range is in UTF-16 units: one past an astral character's two units is stale, the exact
/// length is the whole heading.
#[gpui::test]
fn an_ime_delete_counts_utf16_units(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# N\n\n## Hi 😀 there\n\nbody\n");
    draw(cx, &ws, (390., 844.));
    let heading = block_with_text(&ws, cx, "Hi 😀 there");
    select_text(&ws, cx, heading, 0, 0);
    let before = body_text(&ws, cx, heading);
    assert_eq!(before.encode_utf16().count(), 11);
    ws.update_in(cx, |w, window, cx| {
        w.editor.clone().expect("the note").update(cx, |e, cx| {
            e.replace_text_in_range(Some(0..12), "", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, heading),
        before,
        "12 is one past the end"
    );
    ws.update_in(cx, |w, window, cx| {
        w.editor.clone().expect("the note").update(cx, |e, cx| {
            e.replace_text_in_range(Some(0..11), "", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, heading), "", "11 is the whole heading");
}

/// A3 "The save pulse": one pear line sweeps along the status hairline over its
/// 160 ms and is gone; the status word alone carries the state after.
#[gpui::test]
fn writing_surface_the_save_pulse_breathes_once(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| {
        w.unsaved = false;
        w.status = super::SaveStatus::Saved;
        w.save_pulse = Some(motion::now());
        w.last_save_pulse = Some(motion::now());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    if let Some(start) = cx.debug_bounds("save-pulse") {
        assert!(
            start.size.width <= px(1.),
            "it starts as a point: {start:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(80)));
    draw(cx, &ws, (1360., 900.));
    let mid = cx.debug_bounds("save-pulse").expect("the breath is out");
    assert!(
        mid.size.width > px(100.),
        "the pear line swept along the hairline: {mid:?}"
    );
    motion::freeze(Some(Duration::from_millis(200)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("save-pulse").is_none(),
        "the 160 ms are over; nothing redraws"
    );
    motion::freeze(None);
}

/// The refused group takes the sidebar's keyboard cursor on the desktop and in the drawer:
/// the arrows reach it, Enter opens the explanation, Esc closes it (§2.3).
#[gpui::test]
fn the_refused_row_takes_the_sidebar_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        true,
    );
    let key = ws.read_with(cx, |w, _| crate::tree_keys::refused_key(&w.refused[0]));
    let path = ws.read_with(cx, |w, _| w.refused[0].path.clone());
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    // F6's route: the keys on the sidebar, the cursor on the open note's row.
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (1360., 900.));
    // End goes to the group after the tree; its row is ringed while the keys are here.
    cx.simulate_keystrokes("end");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.tree_cursor.as_deref(), Some(key.as_str()));
        assert_eq!(w.tree_lit.as_deref(), Some(key.as_str()));
    });
    assert!(
        cx.debug_bounds("sidebar-label-focused").is_some(),
        "the refused row is ringed"
    );
    // Enter: the explanation, with the page behind it unchanged.
    let current = ws.read_with(cx, |w, _| w.current.clone());
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
        assert_eq!(w.current, current);
    });
    // Esc, with the dialog's keys, closes it back to the row.
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| assert!(w.refused_dialog.is_none()));
    // The drawer has the same rows and the same keys. The layout change itself closes the
    // drawer, so it settles first; then it opens over the page. A tablet is a finger even though
    // the test window's pointer is a mouse.
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (820., 1100.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (820., 1100.));
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (820., 1100.));
    cx.simulate_keystrokes("end");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.tree_cursor.as_deref(), Some(key.as_str()));
        assert_eq!(w.tree_lit.as_deref(), Some(key.as_str()));
    });
    assert!(
        cx.debug_bounds("touch-row-ring").is_some(),
        "the drawer's refused row is ringed"
    );
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()))
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| assert!(w.refused_dialog.is_none()));
}

/// QA 59: the keyboard toolbar rides on the IME (design-notes 11.8). It is drawn whenever the
/// caret is in the note and the keyboard is up: at cold launch, and after a physical key arrives
/// while the IME stays up. "Hide keyboard" takes it away until the IME is shown again.
#[gpui::test]
fn writing_surface_the_keyboard_toolbar_follows_the_ime(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (390., 844.));
    // The note is open and the caret sits in the body paragraph, as after opening a note.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let end = e.core.text_of(block).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    let at = cx
        .debug_bounds("kb-toolbar")
        .expect("the IME is up and the caret is in the note: the toolbar rides on it");
    // A physical key while the IME stays up (Ctrl+Z injected by adb, or a tablet's keyboard with
    // the on-screen one open): hints come on, and the toolbar stays — the IME is what it sits on.
    cx.simulate_keystrokes("ctrl-z");
    draw(cx, &ws, (390., 844.));
    let after_key = cx
        .debug_bounds("kb-toolbar")
        .expect("a physical key does not take the toolbar away while the IME is up");
    assert_eq!(after_key, at, "it stays where it was");
    // Hide keyboard (the right-hand key) puts it away; showing the IME again brings it back.
    cx.simulate_click(
        point(after_key.right() - px(22.), after_key.center().y),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "Hide keyboard takes the toolbar away"
    );
    // The IME hides, then the next tap in the text shows it again: an inset change, which the
    // platform reports by refreshing the window.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "no IME: there is nothing to sit on"
    );
    crate::delu_mobile::set_keyboard(320.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_some(),
        "the IME is shown again: the toolbar is back"
    );
    crate::delu_mobile::set_keyboard(0.);
}

/// 代码编辑器快捷键: ⌥↑/↓ moves the line in
/// the code mode and the whole block in the standard mode, as one undoable step.
#[gpui::test]
fn code_editor_keys_move_the_line_while_standard_moves_the_block(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none\n\nsecond\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    assert_eq!(blocks.len(), 2, "two body paragraphs: {blocks:?}");
    let (a, b) = (blocks[0].0, blocks[1].0);
    // A soft break inside the first paragraph: "one" and "two" are lines of
    // one block, as the line commands need.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(delu_doc::editor::core::Pos::new(a, 3));
            e.core.insert_text("\ntwo");
            e.core.break_coalescing();
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
    assert_eq!(text_blocks(&ws, cx).len(), 2);
    // Code mode on: the last line of the first block moves into the next block.
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("alt-down");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one");
    assert_eq!(body_text(&ws, cx, b), "two\nsecond");
    // One undo brings the line back.
    // The test keymap is the Mac-spelled base on every platform (no `shortcuts::pc_binding`).
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
    assert_eq!(body_text(&ws, cx, b), "second");
    // Standard mode: the same key moves the whole block below the next one.
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = false;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("alt-down");
    draw(cx, &ws, (1200., 800.));
    let order: Vec<delu_doc::model::BlockId> =
        text_blocks(&ws, cx).into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, vec![b, a], "the block moved, not a line");
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
}

/// The code editor's keys live in their own context, after the standard table:
/// same depth, later binding, so they win the strokes they share.
#[gpui::test]
fn code_mode_binds_zed_line_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::editor::keymap::bind_keys(cx);
        // SkipOccurrence's chord lives here, after ⌘K 搜索文档.
        crate::app::bind_keys(cx);
        let bindings = cx.key_bindings();
        let keymap = bindings.borrow();
        let has = |name: &str| {
            keymap.bindings().any(|b| {
                b.action().name() == name
                    && b.predicate()
                        .is_some_and(|p| p.to_string().contains("EditorCode"))
            })
        };
        for name in [
            "editor::MoveLinesUp",
            "editor::MoveLinesDown",
            "editor::DuplicateLinesUp",
            "editor::DuplicateLinesDown",
            "editor::DeleteLine",
            "editor::InsertLineBelow",
            "editor::InsertLineAbove",
            "editor::SelectLine",
            "editor::JoinLines",
            "editor::IndentLines",
            "editor::OutdentLines",
            "editor::ToggleCase",
            "editor::SelectNextOccurrence",
            "editor::SelectAllOccurrences",
            "editor::SkipOccurrence",
            "editor::UndoSelection",
            "editor::AddCaretAbove",
            "editor::AddCaretBelow",
            "editor::ExpandSelection",
            "editor::ShrinkSelection",
        ] {
            assert!(has(name), "{name} has a code-mode binding");
        }
        // The plain arrow moves are the strokes the whole mode hinges on.
        let alt_arrow = |name: &str, key: &str| {
            keymap.bindings().any(|b| {
                b.action().name() == name
                    && b.keystrokes().first().is_some_and(|k| {
                        k.key() == key
                            && k.modifiers().alt
                            && !k.modifiers().shift
                            && !k.modifiers().control
                            && !k.modifiers().platform
                    })
            })
        };
        assert!(alt_arrow("editor::MoveLinesDown", "down"));
        assert!(alt_arrow("editor::MoveLinesUp", "up"));
    });
}

/// The code editor's ⌘D family: the word,
/// then the next occurrence, then typing at both carets as one edit.
#[gpui::test]
fn code_editor_keys_select_occurrences_and_type_at_each(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha beta alpha\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, block, 2, 2);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-d");
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-d");
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("X");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "X beta X");
    // One undo takes both replacements back, with the two carets in place.
    // The test keymap is the Mac-spelled base on every platform (no `shortcuts::pc_binding`).
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "alpha beta alpha");
}

/// Alt+click adds a caret where it lands in code mode; typing replaces at both.
#[gpui::test]
fn code_mode_alt_click_adds_a_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, block, 0, 0);
    draw(cx, &ws, (1200., 800.));
    let at = caret_point(&ws, cx, block, 4) + point(px(1.), px(6.));
    let alt = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, alt);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, alt);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("X");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "Xone Xtwo");
}

/// NF1: a speculative table built at 1000 must not paint the 1280 wrap. The width change drops
/// it; the carried run and the drop slot survive, and the next pointer move rebuilds from the
/// editor's fresh layout.
/// A held drag at a stable width is the control: the per-unit deltas match that wrap.
/// Smart punctuation runs at every caret in code mode when the carets sit in
/// different blocks, and one undo takes both dashes back.
#[gpui::test]
fn code_mode_smart_punctuation_reaches_every_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha\n\nbeta\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    assert_eq!(blocks.len(), 2, "two paragraphs: {blocks:?}");
    let (a, b) = (blocks[0].0, blocks[1].0);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    let at = caret_point(&ws, cx, b, 4) + point(px(1.), px(6.));
    let alt = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, alt);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, alt);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("--");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha—");
    assert_eq!(body_text(&ws, cx, b), "beta—");
    // As with one caret (W5), the first undo gives the typed dashes back and
    // the second undoes the typing itself.
    // The test keymap is the Mac-spelled base on every platform (no `shortcuts::pc_binding`).
    let undo = "cmd-z";
    cx.simulate_keystrokes(undo);
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha--");
    assert_eq!(body_text(&ws, cx, b), "beta--");
    cx.simulate_keystrokes(undo);
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha");
    assert_eq!(body_text(&ws, cx, b), "beta");
}

/// The release self-test's `new-document-save` scenario, as a render test: ⌘N's
/// document starts in its (empty) title by design, typed words go to the title,
/// Enter moves into the body, and the body words land there. Dispatched exactly
/// as the scenario dispatches; the test platform routes keys to the focused
/// editor at once, where a real window needs its first frame drawn before
/// action keys follow focus (the scenario draws one and waits for focus).
#[gpui::test]
fn a_new_note_takes_title_then_body_keys_without_a_frame(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| w.create_doc(None, window, cx));
    // Dispatch exactly as `selftest::type_text`/`key` do.
    cx.update(|window, cx| {
        for ch in "Self-test needle".chars() {
            let s = ch.to_string();
            window.dispatch_keystroke(
                gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: if ch == ' ' { "space".into() } else { s.clone() },
                    key_char: Some(s),
                },
                cx,
            );
        }
        let enter = crate::shortcuts::parse_key("enter").expect("enter parses");
        window.dispatch_keystroke(enter, cx);
        for ch in "bodyneedle".chars() {
            let s = ch.to_string();
            window.dispatch_keystroke(
                gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: s.clone(),
                    key_char: Some(s),
                },
                cx,
            );
        }
    });
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the new note is open").read(cx);
        assert_eq!(
            e.core.doc.title.plain_text(),
            "Self-test needle",
            "the typed words are the title"
        );
        assert!(
            e.core.doc.plain_text().contains("bodyneedle"),
            "the words after Enter are the body, got {:?}",
            e.core.doc.plain_text()
        );
    });
}

/// The Default→Folder fold must not fire while the first listing is still
/// out (`start_later`): a frame drawn before the hand-back would leave
/// View::Default, `loaded` would skip opening the start note, and first
/// launch would land on the folder page (macOS VM self-test dump:
/// view=Folder, current=None). Once the listing lands, the fold applies.
#[gpui::test]
fn the_folder_fold_waits_for_the_first_listing(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        w.start_later = true;
        w.current = None;
        w.editor = None;
        w.view = View::Default;
        // shell_home must not open a note itself in this test (it would mask
        // the fold): hold the home the way a step to the library does.
        w.shell_hold_home();
        cx.notify();
        let _ = window;
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Default,
        "no fold while the first listing is still out"
    );
    ws.update(cx, |w, cx| {
        w.start_later = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Folder,
        "the fold applies once the listing has landed"
    );
}

/// Design-notes 11.6: pinch belongs to the Graph, never to text (text size
/// is a setting). There is no pinch handler on the editor at all, so the
/// touch recognizer's two-finger pinch — the same `PinchEvent` a trackpad
/// sends — zooms nothing either.
#[gpui::test]
fn a_touch_pinch_on_text_does_not_zoom_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Title\n\nFirst paragraph for the pinch test, long enough to lay out over several lines in the editor pane today.\n\nSecond paragraph follows here with more words to fill the page out.\n",
    );
    draw(cx, &ws, (1280., 800.));
    draw(cx, &ws, (1280., 800.));
    let before = crate::settings::prefs().doc_size.clone();
    let (block, _) = text_block(&ws, cx);
    let centre = caret_point(&ws, cx, block, 10);
    let (cx0, cy0) = (f32::from(centre.x), f32::from(centre.y));
    let touch = |id: u64, phase, x: f32, y: f32| gpui::TouchEvent {
        id: gpui::TouchId(id),
        phase,
        position: gpui::point(px(x), px(y)),
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(1, gpui::TouchPhase::Started, cx0 - 30., cy0));
    cx.simulate_event(touch(2, gpui::TouchPhase::Started, cx0 + 30., cy0));
    // Spread the fingers 60 -> 380 px: unguarded, the accumulated pinch
    // delta would zoom the text in several steps.
    for i in 1..=8 {
        let spread = 30. + 20. * i as f32;
        cx.simulate_event(touch(1, gpui::TouchPhase::Moved, cx0 - spread, cy0));
        cx.simulate_event(touch(2, gpui::TouchPhase::Moved, cx0 + spread, cy0));
    }
    cx.simulate_event(touch(1, gpui::TouchPhase::Ended, cx0 - 190., cy0));
    cx.simulate_event(touch(2, gpui::TouchPhase::Ended, cx0 + 190., cy0));
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        crate::settings::prefs().doc_size,
        before,
        "a touch pinch on text zooms nothing: text size is a setting"
    );
}

/// The same gesture from a trackpad (a plain `PinchEvent`, no touch
/// modality) does nothing either: the handler is gone, not gated.
#[gpui::test]
fn a_trackpad_pinch_on_text_does_not_zoom_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Title\n\nFirst paragraph for the pinch test, long enough to lay out over several lines in the editor pane today.\n\nSecond paragraph follows here with more words to fill the page out.\n",
    );
    draw(cx, &ws, (1280., 800.));
    draw(cx, &ws, (1280., 800.));
    let before = crate::settings::prefs().doc_size.clone();
    let (block, _) = text_block(&ws, cx);
    let centre = caret_point(&ws, cx, block, 10);
    cx.simulate_event(gpui::PinchEvent {
        position: centre,
        delta: 0.4,
        modifiers: gpui::Modifiers::default(),
        phase: gpui::TouchPhase::Moved,
    });
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        crate::settings::prefs().doc_size,
        before,
        "a trackpad pinch over the note zooms nothing: text size is a setting"
    );
}

/// The web form of the same gesture: a browser reports a trackpad pinch as
/// a Ctrl+wheel `ScrollEvent`. Over text it must do nothing — no zoom, and
/// no scroll either (the Capture swallow in the editor's paint; the page
/// itself is gpui_web's preventDefault at the platform layer).
#[gpui::test]
fn a_ctrl_wheel_over_text_neither_zooms_nor_scrolls_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Title\n\nFirst paragraph for the pinch test, long enough to lay out over several lines in the editor pane today.\n\nSecond paragraph follows here with more words to fill the page out.\n\nThird paragraph piling on words so the note runs past the bottom of the pane today.\n\nFourth paragraph with still more words, and a fifth clause to keep the page full.\n\nFifth paragraph piling on, so a wheel that fell through would have somewhere to scroll.\n\nSixth paragraph, seventh sentence's worth of words to fill the last of the pane.\n",
    );
    draw(cx, &ws, (1280., 800.));
    draw(cx, &ws, (1280., 800.));
    let before = crate::settings::prefs().doc_size.clone();
    let (block, _) = text_block(&ws, cx);
    let centre = caret_point(&ws, cx, block, 10);
    // Ctrl (a browser's pinch) and the platform's zoom key: Command on macOS, Ctrl elsewhere.
    // Super on Linux and Windows is no zoom key, so its wheel scrolls as any other.
    let secondary = cx.update(|_, cx| gpui::Modifiers::secondary_key(cx));
    for modifiers in [
        gpui::Modifiers {
            control: true,
            ..Default::default()
        },
        secondary,
    ] {
        for _ in 0..6 {
            cx.simulate_event(gpui::ScrollEvent {
                position: centre,
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-480.))),
                modifiers,
                ..Default::default()
            });
        }
        draw(cx, &ws, (1280., 800.));
    }
    let after = caret_point(&ws, cx, block, 10);
    assert_eq!(
        crate::settings::prefs().doc_size,
        before,
        "a modifier wheel over the note zooms nothing: text size is a setting"
    );
    assert!(
        (f32::from(after.x) - f32::from(centre.x)).abs() < 0.01
            && (f32::from(after.y) - f32::from(centre.y)).abs() < 0.01,
        "a modifier wheel over the note scrolls nothing either: {centre:?} -> {after:?}"
    );
}

/// B2 (spec-beta2-seam-rootcause): a split taken, typed in, and deleted back
/// to the seam snapshots keeps its seam space across a save, a reader sync,
/// and an external adoption that replaces the whole Core with fresh block
/// ids. The adoption is the step that drops the record without the carry.
#[gpui::test]
fn delayed_split_merge_restores_the_seam_space_after_a_save_reader_sync_and_adoption(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nPut a bench outside every third doorway and the street would look after itself.\n",
    );
    draw(cx, &ws, (1360., 900.));
    let bench_text =
        "Put a bench outside every third doorway and the street would look after itself.";
    let seam_at = bench_text.find("every ").expect("the seam") + 6;
    let (path, bench_id) = ws.read_with(cx, |w, cx| {
        let id = w.current.clone().expect("the note is open");
        let path = w
            .store
            .file_path(&w.store.key(&id))
            .expect("the note's file");
        let e = w.editor.as_ref().expect("the editor").read(cx);
        let bench = e
            .core
            .doc
            .blocks
            .iter()
            .find(|b| b.text.text == bench_text)
            .expect("the bench paragraph")
            .id;
        (path, bench)
    });
    ws.update_in(cx, |w, _window, cx| {
        let ed = w.editor.clone().expect("the editor");
        ed.update(cx, |e, _| {
            e.core.sel = Selection::caret(Pos::new(bench_id, seam_at));
        });
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("zq");
    cx.simulate_keystrokes("backspace backspace");
    // Let the reader mirror sync and any autosave timer run, then flush so
    // the saved file holds the two halves.
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(ws.update(cx, |w, cx| w.flush(cx)), "the save lands");
    let halves_before: Vec<String> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the editor").read(cx);
        e.core
            .doc
            .blocks
            .iter()
            .map(|b| b.text.text.clone())
            .collect()
    });
    assert!(
        halves_before
            .iter()
            .any(|t| t == "Put a bench outside every"),
        "{halves_before:?}"
    );
    // An outside edit elsewhere in the file forces the fresh-Core adoption.
    let mut saved = std::fs::read_to_string(&path).expect("the saved note");
    saved.push_str("\nAn outside paragraph.\n");
    std::fs::write(&path, saved).expect("written by another program");
    assert!(ws.update(cx, |w, cx| w.refresh_external(None, cx)));
    let (ids, caret) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the editor").read(cx);
        let ids: Vec<_> = e.core.doc.blocks.iter().map(|b| b.id).collect();
        (ids, e.core.sel.head)
    });
    assert!(
        ids.contains(&bench_id),
        "the paragraphs that did not change keep their ids"
    );
    assert_eq!(caret.offset, 0, "caret still at the second half's start");
    assert_ne!(caret.block, bench_id);
    cx.simulate_keystrokes("backspace");
    cx.run_until_parked();
    let joined = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the editor").read(cx);
        e.core
            .doc
            .blocks
            .iter()
            .map(|b| b.text.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    });
    assert!(
        joined.contains("Put a bench outside every third doorway"),
        "the seam space restored after adoption: {joined}"
    );
    assert!(!joined.contains("everythird"), "{joined}");
}

/// B2 companion: the seam record also survives a sibling-window sync (the
/// peer Core clone path through `receive_document`).
#[gpui::test]
async fn split_seam_survives_sibling_window_sync(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (a, cx) = open_with_text(
        cx,
        "# Parking\n\nPut a bench outside every third doorway and the street would look after itself.\n",
    );
    draw(cx, &a, (1360., 900.));
    let id = a.read_with(cx, |w, _| w.current.clone().expect("open"));
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    // Split in A, type and delete back to the snapshots, then sync to B.
    a.update_in(cx, |w, window, cx| {
        let bench_text =
            "Put a bench outside every third doorway and the street would look after itself.";
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let bench = e
                .core
                .doc
                .blocks
                .iter()
                .find(|b| b.text.text == bench_text)
                .expect("the bench paragraph")
                .id;
            let at = bench_text.find("every ").expect("the seam") + 6;
            e.core.sel = Selection::caret(Pos::new(bench, at));
            e.core.enter();
            e.core.insert_text("zq");
            e.core.backspace();
            e.core.backspace();
        });
        w.sync_document(window, cx);
    });
    cx.run_until_parked();
    // Merge in B: the seam space is restored there too.
    b.update(cx, |w, _window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let second = e
                .core
                .doc
                .blocks
                .iter()
                .find(|blk| blk.text.text.starts_with("third doorway"))
                .expect("the second half")
                .id;
            e.core.sel = Selection::caret(Pos::new(second, 0));
            e.core.backspace();
        });
        let ed = w.editor.as_ref().expect("editor").read(cx);
        let joined = ed
            .core
            .doc
            .blocks
            .iter()
            .map(|blk| blk.text.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined.contains("every third doorway") && !joined.contains("everythird"),
            "sibling merge restored the seam space: {joined}"
        );
    })
    .expect("merged in the sibling window");
}

/// Round-3 review: a busy pause's recovery copy must not survive a later
/// normal save. Pause busy, come back, type more (the autosave timer
/// replaces the landed waiter), save: no copy is left to resurrect as a
/// second note at the next open.
#[gpui::test]
fn busy_pause_then_return_type_and_save_leaves_no_recovery_copy(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    type_ccc_unsaved(&ws, cx);
    let guard = ws.update_in(cx, |w, window, cx| {
        let guard = w
            .store
            .begin_file_task()
            .expect("no file task is running yet");
        w.flush_on_window_inactive(window, cx);
        assert!(w.unsaved, "pause did not settle while busy");
        guard
    });
    assert_eq!(
        recovery_files_with("CCC").len(),
        1,
        "one recovery copy at the busy pause"
    );
    drop(guard);
    // Return and type (no executor pump in between: the landed waiter
    // never runs), then save explicitly.
    type_ccc_unsaved(&ws, cx);
    ws.update_in(cx, |w, _window, cx| {
        assert!(w.flush(cx), "the save after returning");
    });
    assert!(
        recovery_files_with("CCC").is_empty(),
        "the normal save discarded the pause copy (one note at reopen)"
    );
    let saved = std::fs::read_to_string(&path).expect("read");
    assert!(saved.contains("CCCCCC"), "{saved}");
}

/// Round-3 review: two busy pauses on the same note leave one copy,
/// replaced not added; the landed flush then discards it.
#[gpui::test]
fn two_busy_pauses_leave_one_recovery_copy(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("a file")
    });
    type_ccc_unsaved(&ws, cx);
    let guard = ws.update_in(cx, |w, window, cx| {
        let guard = w
            .store
            .begin_file_task()
            .expect("no file task is running yet");
        w.flush_on_window_inactive(window, cx);
        w.flush_on_window_inactive(window, cx);
        guard
    });
    assert_eq!(
        recovery_files_with("CCC").len(),
        1,
        "one copy per note at a time, replaced not added"
    );
    drop(guard);
    cx.run_until_parked();
    assert!(
        recovery_files_with("CCC").is_empty(),
        "the landed save discarded the copy"
    );
    let saved = std::fs::read_to_string(&path).expect("read");
    assert!(saved.contains("CCC"), "{saved}");
}

/// Round-3 review: pause busy on note A, switch to B and back in between;
/// the switch save of A discards A's pause copy, so reopening later
/// brings back one note A, not A plus a copy.
#[gpui::test]
fn busy_pause_copy_is_discarded_when_switching_notes_saves(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    let (id_a, id_b, path_a) = ws.read_with(cx, |w, _| {
        let find = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("a note")
        };
        let a = find("Parking");
        let p = w.store.file_path(&w.store.key(&a)).expect("a file");
        (a, find("Newsletter"), p)
    });
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    type_ccc_unsaved(&ws, cx);
    let guard = ws.update_in(cx, |w, window, cx| {
        let guard = w
            .store
            .begin_file_task()
            .expect("no file task is running yet");
        w.flush_on_window_inactive(window, cx);
        guard
    });
    assert_eq!(
        recovery_files_with("CCC").len(),
        1,
        "copy at the busy pause"
    );
    drop(guard);
    ws.update_in(cx, |w, window, cx| w.open(&id_b, window, cx));
    ws.update_in(cx, |w, window, cx| w.open(&id_a, window, cx));
    assert!(
        recovery_files_with("CCC").is_empty(),
        "the switch save of A discarded its pause copy"
    );
    let saved = std::fs::read_to_string(&path_a).expect("read");
    assert!(saved.contains("CCC"), "{saved}");
}

/// A windowed long block scrolled to its end paints its last rows. Regression:
/// the paint loops clamped the row index handed to GPUI to the built band's
/// length, so on a scrolled long block the walk started hundreds of rows
/// early and broke after one bandful, leaving the tail blank (Android,
/// keyboard down at the end of a note).
#[gpui::test]
fn windowed_long_block_paints_its_last_rows(cx: &mut TestAppContext) {
    let para = "The quick brown fox jumps over the lazy dog while the morning light spills across the valley. ".repeat(80);
    let text = format!("# T\n\n{para}");
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_blocks(&ws, cx).into_iter().next().expect("body");
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: 1,
                offset_in_item: px(1_000_000.),
            });
            cx.notify();
        });
    });
    repaint_note(&ws, cx);
    let glyphs = painted_glyphs_at(&ws, cx, block, (390., 844.));
    let last_byte = para.trim_end().len();
    let max_painted = glyphs.iter().map(|(i, _)| *i).max().unwrap_or(0);
    assert!(
        glyphs.iter().any(|(i, _)| *i + 1 >= last_byte),
        "the last line's glyphs paint (max painted byte index {max_painted}, text {last_byte} bytes)"
    );
}

/// ↑ ↓ keep the column they started from only until the text changes: after Backspace they used
/// to jump back to it.
#[gpui::test]
fn an_edit_ends_the_column_up_and_down_keep(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    let line = "alpha bravo charlie delta echo foxtrot";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{line}\n\n{line}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (first, second) = (blocks[0].0, blocks[1].0);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(first, 29));
            window.focus(&e.focus_handle(cx), cx);
        });
    });
    draw(cx, &ws, (1440., 900.));
    // → ends any column, so ↓ takes it from offset 30.
    cx.simulate_keystrokes("right down");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(ed.read_with(cx, |e, _| e.core.sel.head.block), second);
    for _ in 0..15 {
        cx.simulate_keystrokes("backspace");
    }
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("up");
    draw(cx, &ws, (1440., 900.));
    let head = ed.read_with(cx, |e, _| e.core.sel.head);
    assert_eq!(head.block, first);
    assert!(head.offset <= 17, "the caret's own column: {}", head.offset);
}

/// A word picked by a finger ends the column too, as a mouse click does.
#[gpui::test]
fn a_finger_s_selection_ends_the_column_up_and_down_keep(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    let line = "alpha bravo charlie delta echo foxtrot";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{line}\n\n{line}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (first, second) = (blocks[0].0, blocks[1].0);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(first, 29));
            window.focus(&e.focus_handle(cx), cx);
        });
    });
    draw(cx, &ws, (1440., 900.));
    // → ends any column; ↓ then ↑ keeps offset 30's.
    cx.simulate_keystrokes("right down up");
    draw(cx, &ws, (1440., 900.));
    let at = caret_point(&ws, cx, first, 7) + point(px(1.), px(6.));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            assert!(e.touch_select_word_at(at, window, cx), "a word");
        });
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let head = ed.read_with(cx, |e, _| e.core.sel.head);
    assert_eq!(head.block, second);
    assert!(head.offset <= 14, "the word's column: {}", head.offset);
}

/// Closing find leaves its hit selected and no table cells painted over it.
#[gpui::test]
fn closing_find_drops_the_selected_table_cells(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\n| a | b |\n| --- | --- |\n| one | two |\n\nneedle\n",
    );
    draw(cx, &ws, (1440., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            let cell = e
                .core
                .units()
                .iter()
                .find_map(|u| e.core.cell_edge_sel(u.id, true))
                .expect("a table cell");
            e.core.select_cells(cell);
            e.open_find(false, window, cx);
        });
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("needle");
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| ed.update(cx, |e, cx| e.close_find(window, cx)));
    ed.read_with(cx, |e, _| {
        assert_eq!(e.core.selected_text(), "needle");
        assert!(e.core.cell_sel.is_none());
    });
}

/// The words of the page's lines, as they show.
fn shown_lines(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, cx| {
        let core = &w.editor.as_ref().expect("the note").read(cx).core;
        core.units()
            .iter()
            .filter(|u| u.id != crate::editor::core::TITLE)
            .filter_map(|u| core.text_of(u.id).map(|t| t.text.clone()))
            .collect()
    })
}

/// A toggle is a folded callout (BRIEF: `> [!note]-`): it folds and opens by a click and by a
/// tap, and neither writes the file, so it comes back folded.
#[gpui::test]
fn a_toggle_folds_and_opens_by_click_and_tap(cx: &mut TestAppContext) {
    let text = "# N\n\nabove\n\n> [!note]-\n> **Sources**\n>\n> folded words\n\nbelow\n";
    let folded = ["N", "above", "Sources", "below"];
    let open = ["N", "above", "Sources", "folded words", "below"];
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1200., 800.));
    assert_eq!(shown_lines(&ws, cx), folded);
    for tap in [false, true] {
        cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, tap));
        let size = if tap { (390., 844.) } else { (1200., 800.) };
        draw(cx, &ws, size);
        for now in [&open[..], &folded[..]] {
            let at = cx
                .debug_bounds("toggle-chevron")
                .expect("the chevron")
                .center();
            if tap {
                phone_touch(cx, 7, gpui::TouchPhase::Started, at);
                phone_touch(cx, 7, gpui::TouchPhase::Ended, at);
            } else {
                cx.simulate_click(at, Modifiers::none());
            }
            draw(cx, &ws, size);
            assert_eq!(shown_lines(&ws, cx), now, "tap: {tap}");
        }
    }
    crate::clock::advance(std::time::Duration::from_secs(3));
    draw(cx, &ws, (390., 844.));
    assert_eq!(note_file(&ws, cx), text, "folding is never written");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Folding with the caret inside, a word still composing: the word is committed where it was
/// typed, the caret goes to the end of the title line, the keys stay, and typing is in sight.
#[gpui::test]
fn folding_a_toggle_under_the_caret_keeps_typing_in_sight(cx: &mut TestAppContext) {
    fold_under_the_caret(cx, false);
}

#[gpui::test]
fn a_tap_folding_a_toggle_under_the_caret_keeps_typing_in_sight(cx: &mut TestAppContext) {
    fold_under_the_caret(cx, true);
}

fn fold_under_the_caret(cx: &mut TestAppContext, tap: bool) {
    use crate::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler;
    let text = "# N\n\n> [!note]+\n> Sources\n>\n> folded words\n\nbelow\n";
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, tap));
    let size = if tap { (390., 844.) } else { (1200., 800.) };
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, size);
    let title = block_with_text(&ws, cx, "Sources");
    let inside = block_with_text(&ws, cx, "folded words");
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note"));
    ed.update_in(cx, |e, window, cx| {
        window.focus(&e.focus, cx);
        e.core.sel = Selection::caret(Pos::new(inside, "folded words".len()));
        e.replace_and_mark_text_in_range(None, " more", None, window, cx);
    });
    draw(cx, &ws, size);
    let at = cx
        .debug_bounds("toggle-chevron")
        .expect("the chevron")
        .center();
    if tap {
        phone_touch(cx, 7, gpui::TouchPhase::Started, at);
        phone_touch(cx, 7, gpui::TouchPhase::Ended, at);
    } else {
        cx.simulate_click(at, Modifiers::none());
    }
    draw(cx, &ws, size);
    cx.update(|window, cx| {
        let e = ed.read(cx);
        assert_eq!(e.core.block_sel, None, "tap: {tap}");
        assert_eq!(
            e.core.sel,
            Selection::caret(Pos::new(title, "Sources".len()))
        );
        assert!(e.focus.is_focused(window), "the keys stay");
    });
    cx.simulate_input("!");
    draw(cx, &ws, size);
    assert_eq!(shown_lines(&ws, cx), ["N", "Sources!", "below"]);
    assert_eq!(
        body_text(&ws, cx, inside),
        "folded words more",
        "tap: {tap}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A fold made in another window of the note takes this window's caret out of what it hides.
#[gpui::test]
fn a_heading_folded_in_another_window_takes_the_caret_to_it(cx: &mut TestAppContext) {
    fold_in_another_window(cx, "# N\n\n## Head\n\ninside\n", "Head");
}

#[gpui::test]
fn a_toggle_folded_in_another_window_takes_the_caret_to_its_title(cx: &mut TestAppContext) {
    fold_in_another_window(cx, "# N\n\n> [!note]+\n> Head\n>\n> inside\n", "Head");
}

#[gpui::test]
fn code_folded_in_another_window_takes_the_caret_to_the_line_above(cx: &mut TestAppContext) {
    fold_in_another_window(cx, "# N\n\n```\ninside\n```\n", "N");
}

fn fold_in_another_window(cx: &mut TestAppContext, text: &str, title: &str) {
    use crate::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1200., 800.));
    let inside = block_with_text(&ws, cx, "inside");
    let head = block_with_text(&ws, cx, title);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note"));
    ed.update_in(cx, |e, window, cx| {
        window.focus(&e.focus, cx);
        e.core.sel = Selection::caret(Pos::new(inside, 2));
        let mut next = e.core.clone();
        if let Some(toggle) = next
            .parent_of(inside)
            .filter(|p| p.is_toggle())
            .map(|p| p.id)
        {
            next.toggle_callout(toggle);
        } else if !next.set_code_folded(inside, true) {
            next.toggle_fold(head);
        }
        e.receive_document(&next, cx);
        assert_eq!(e.core.sel, Selection::caret(Pos::new(head, title.len())));
        assert_eq!(e.core.block_sel, None);
    });
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("!");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, head), format!("{title}!"), "{text}");
    assert_eq!(body_text(&ws, cx, inside), "inside", "{text}");
}

/// A link, a comment or a search result that points into a folded section opens it.
#[gpui::test]
fn a_jump_or_find_into_a_folded_section_opens_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n## Head\n\ninside\n");
    draw(cx, &ws, (1200., 800.));
    let head = block_with_text(&ws, cx, "Head");
    let inside = block_with_text(&ws, cx, "inside");
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note"));
    let folded = ["N", "Head"];
    for find in [false, true] {
        ed.update(cx, |e, _| e.core.toggle_fold(head));
        assert_eq!(shown_lines(&ws, cx), folded);
        ed.update_in(cx, |e, window, cx| {
            if find {
                e.open_find(false, window, cx);
            } else {
                e.scroll_to_block(inside, cx);
            }
        });
        draw(cx, &ws, (1200., 800.));
        if find {
            cx.simulate_input("inside");
            draw(cx, &ws, (1200., 800.));
        }
        assert_eq!(
            shown_lines(&ws, cx),
            ["N", "Head", "inside"],
            "find: {find}"
        );
    }
}

/// "Toggle" from the "/" list and the + menu stays open while it is written, and Find opens a
/// folded one to show what it hid.
#[gpui::test]
fn a_new_toggle_is_written_open_and_find_reaches_into_it(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, "# N\n\nabove\n");
    draw(cx, &ws, (1200., 800.));
    let above = block_with_text(&ws, cx, "above");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(above, "above".len()));
            e.core.enter();
            e.run_slash(crate::editor::menus::SlashKind::Toggle, window, cx);
            window.focus(&e.focus, cx);
        })
    });
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("hidden words");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(shown_lines(&ws, cx), ["N", "above", "hidden words"]);
    crate::clock::advance(std::time::Duration::from_secs(3));
    draw(cx, &ws, (1200., 800.));
    let file = note_file(&ws, cx);
    assert!(file.contains("> [!note]-\n> hidden words"), "{file}");

    // fold it with the caret elsewhere, then look for its words
    let hidden = block_with_text(&ws, cx, "hidden words");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            let toggle = e.core.parent_of(hidden).expect("in the toggle").id;
            e.core.sel = Selection::caret(Pos::new(above, 0));
            e.core.toggle_callout(toggle);
            e.open_find(false, window, cx);
        })
    });
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("words");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(shown_lines(&ws, cx), ["N", "above", "hidden words"]);
}

/// On a phone the comments are icons in a column beside the text, painted over the page: the
/// find box ends with the text rather than under them.
#[gpui::test]
fn the_find_box_leaves_the_comment_icons_their_column(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nparking costs money\n");
    let phone = (360., 780.);
    draw(cx, &ws, phone);
    let block = block_with_text(&ws, cx, "parking");
    seed_comments(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.reader.cards[0].block = Some(block.0);
        cx.notify();
    });
    draw(cx, &ws, phone);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    cx.update(|window, cx| ed.update(cx, |e, cx| e.open_find(false, window, cx)));
    draw(cx, &ws, phone);
    draw(cx, &ws, phone);
    let find = cx.debug_bounds("popover:find-box").expect("the find box");
    let icon = cx
        .debug_bounds("glyph-tile-seeded-0")
        .expect("the comment's icon");
    assert!(find.right() <= icon.left(), "{icon:?} over {find:?}");
    assert!(find.left() >= px(0.), "{find:?}");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Two libraries: `First.md` of one open in the first window, then the other library brought to
/// the front by a second window. Returns both libraries' folders, the open note's first.
#[cfg(not(target_family = "wasm"))]
fn open_with_the_other_library_in_front(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    use crate::shared_store::SharedStore;
    crate::test_state::fresh(cx);
    let mk = |name: &str| {
        let dir = delu_doc::test_dir::test_dir(&format!("delu-pictures-{name}"));
        std::fs::create_dir_all(&dir).expect("temp library");
        std::fs::write(dir.join(format!("{name}.md")), "# Here\n\ntext\n").expect("note");
        dir
    };
    let (dir_x, dir_y) = (mk("First"), mk("Second"));
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&dir_x)
            .expect("first");
        cx.global::<SharedStore>()
            .add_folder(&dir_y)
            .expect("second");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    let note = ws.read_with(cx, |w, _| {
        let first = w.entries.iter().find(|e| e.meta.rel == "First.md");
        first.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&note, window, cx));
    for _ in 0..3 {
        cx.executor().advance_clock(crate::app::SAVE_DELAY);
        cx.run_until_parked();
    }
    let (x, y) = ws.read_with(cx, |w, _| {
        assert_eq!(
            w.current.as_deref(),
            Some(note.as_str()),
            "the note is open"
        );
        let x = w.store.top_of(&note).expect("in a library");
        let mut keys = w.store.shown_tops().into_iter().map(|t| t.0);
        let y = keys.find(|k| *k != x).expect("two libraries");
        (x, y)
    });
    let mut app = cx.cx.clone();
    let (other, other_cx) = app.add_window_view(Workspace::new);
    other_cx.run_until_parked();
    other.update(other_cx, |w, cx| w.pick_library(&y, cx));
    other_cx.run_until_parked();
    let (dir_x, dir_y) = ws.read_with(cx, |w, _| {
        assert_eq!(
            w.store.active_top().as_ref(),
            Some(&y),
            "the other is in front"
        );
        assert_eq!(w.current.as_deref(), Some(note.as_str()), "the note stayed");
        (
            w.store.top_path(&x).expect("open"),
            w.store.top_path(&y).expect("open"),
        )
    });
    (ws, cx, dir_x, dir_y)
}

/// A picture pasted into a note is stored in that note's library, shows there and goes along
/// with a copy, whichever library is in front.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_pasted_picture_goes_into_its_notes_library(cx: &mut TestAppContext) {
    use delu_doc::model::BlockKind;
    let (ws, cx, dir_x, dir_y) = open_with_the_other_library_in_front(cx);
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0aIDATx\x9cc\0\x01\0\0\x05\0\x01\x0d\x0a\x2d\xb4\0\0\0\0IEND\xaeB\x60\x82";
    let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
    cx.update(|window, cx| {
        ed.update(cx, |e, cx| {
            window.focus(&e.focus_handle(cx), cx);
            let last = e.core.doc.blocks.last().expect("a block").id;
            e.core.caret_to_end_of(last);
            let item = gpui::ClipboardItem::new_image(&picture);
            gpui::EntityInputHandler::paste(e, item, window, cx);
        })
    });
    draw(cx, &ws, (1440., 900.));
    let src = ed.read_with(cx, |e, _| {
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if let BlockKind::Image { src, .. } = &b.kind {
                found = Some(std::path::PathBuf::from(src));
            }
        });
        found.expect("the picture is in the note")
    });
    assert!(src.starts_with(&dir_x) && src.is_file(), "{src:?}");
    let other = crate::store::Store::assets_in(&dir_y);
    let strays = std::fs::read_dir(&other).map_or(0, |d| d.count());
    assert_eq!(strays, 0, "nothing in the other library");
    save_now(&ws, cx);
    let saved = std::fs::read_to_string(dir_x.join("First.md")).expect("saved");
    assert!(saved.contains("](.assets/"), "{saved}");
    ed.update(cx, |e, cx| assert!(e.copy_all(cx)));
    let html = cx.read_from_clipboard().and_then(|item| {
        item.entries().iter().find_map(|e| match e {
            gpui::ClipboardEntry::String(s) => s.html.clone(),
            _ => None,
        })
    });
    let html = html.expect("a copy with formatting");
    assert!(html.contains("data:image/png"), "{html}");
}

/// Quitting when the note cannot be saved keeps its recovery copy with the note's library, so it
/// comes back there and not in the library in front.
#[cfg(unix)]
#[gpui::test]
fn a_recovery_copy_at_quit_stays_with_its_notes_library(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (ws, cx, dir_x, _) = open_with_the_other_library_in_front(cx);
    let own = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        let probe = w
            .store
            .recover_later_for(&w.store.key(&id), &Default::default());
        let probe = probe.expect("a recovery copy");
        std::fs::remove_file(&probe).expect("removed");
        probe.parent().expect("its folder").to_path_buf()
    });
    type_ccc_unsaved(&ws, cx);
    let mode = |m| std::fs::set_permissions(&dir_x, std::fs::Permissions::from_mode(m));
    mode(0o555).expect("read-only");
    ws.update(cx, |w, cx| w.before_quit(cx));
    mode(0o755).expect("writable again");
    let copies = recovery_files_with("CCC");
    assert!(!copies.is_empty(), "a recovery copy was written");
    assert!(
        copies.iter().all(|c| c.parent() == Some(own.as_path())),
        "{copies:?}"
    );
}
