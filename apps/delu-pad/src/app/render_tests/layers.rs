//! What the editor draws for its own text stays in the editor's layer: inside its page mask and
//! under whatever floats over it. The caret is painted by the blink overlay (a sibling view, so a
//! blink never re-renders the editor), the block handle by the page. Neither may escape.

use super::{caret_point, draw, open_with_text, text_blocks};
use crate::app::Workspace;
use crate::editor_theme::Theme;
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px, size};

const WINDOW: (f32, f32) = (860., 700.);

/// Headings (so the outline has rows) over enough paragraphs that the page scrolls.
fn note() -> String {
    let mut s = String::from("# Tour\n\n");
    for n in 1..=12 {
        s.push_str(&format!(
            "## Part {n}\n\nThe words of part {n} run on for a line or two, so the page is long.\n\n"
        ));
    }
    s
}

fn unscale(b: Bounds<gpui::ScaledPixels>, scale: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)),
        size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)),
    )
}

/// Where a quad stands in the frame's drawing: its order, then its place among the quads of that
/// order (the scene keeps painting order inside one). A greater rank paints over a lesser.
type Rank = (u32, usize);

/// The caret-coloured quads of the last frame: where each is painted, clipped to the mask it is
/// drawn under, and its rank.
fn caret_quads(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, Rank)> {
    let caret = gpui::solid_background(Theme::caret());
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .enumerate()
            .filter(|(_, q)| q.background == caret)
            .filter_map(|(i, q)| {
                let drawn =
                    unscale(q.bounds, scale).intersect(&unscale(q.content_mask.bounds, scale));
                (drawn.size.width > px(0.) && drawn.size.height > px(0.))
                    .then_some((drawn, (q.order, i)))
            })
            .collect()
    })
}

/// The rank of the quad that is the panel's own face: the one that fills its bounds.
fn face_rank(cx: &mut VisualTestContext, panel: Bounds<Pixels>) -> Rank {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .enumerate()
            .filter(|(_, q)| {
                let b = unscale(q.bounds, scale);
                (b.origin.x - panel.origin.x).abs() < px(1.)
                    && (b.origin.y - panel.origin.y).abs() < px(1.)
                    && (b.size.width - panel.size.width).abs() < px(1.)
            })
            .map(|(i, q)| (q.order, i))
            .max()
            .expect("the outline panel paints its face")
    })
}

/// A note long enough to scroll, with the keys in the note. `pinned` opens the outline, which in
/// this narrow window floats over the text.
fn open_note(cx: &mut TestAppContext, pinned: bool) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, &note());
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.cat_pinned = pinned;
            cx.notify();
        });
    });
    draw(cx, &ws, WINDOW);
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    draw(cx, &ws, WINDOW);
    (ws, cx)
}

/// [`open_note`] with the outline floating over the text: where it is.
fn floating_outline(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, Bounds<Pixels>) {
    let (ws, cx) = open_note(cx, true);
    let panel = cx
        .debug_bounds("catalogue")
        .expect("a narrow window floats the outline over the text");
    (ws, cx, panel)
}

/// The caret on show at `offset` of `block`, as the blink's on phase leaves it.
fn show_caret(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            let at = crate::editor::core::Pos::new(block, offset);
            e.core.sel = crate::editor::core::Selection {
                anchor: at,
                head: at,
            };
            e.caret_sink.borrow_mut().visible = true;
            cx.notify();
        });
    });
    draw(cx, ws, WINDOW);
}

/// The blocks laid out so that their first line lies under `panel`.
fn under(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    panel: Bounds<Pixels>,
) -> Vec<delu_doc::model::BlockId> {
    let ids: Vec<_> = text_blocks(ws, cx).into_iter().map(|(b, _)| b).collect();
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        ids.into_iter()
            .filter(|b| {
                cache
                    .get(b)
                    .is_some_and(|l| panel.contains(&(l.position_for(0) + point(px(2.), px(8.)))))
            })
            .collect()
    })
}

#[gpui::test]
fn a_caret_under_the_floating_outline_is_not_painted_over_it(cx: &mut TestAppContext) {
    let (ws, cx, panel) = floating_outline(cx);
    let covered = under(&ws, cx, panel);
    let block = *covered
        .first()
        .expect("some text lies under the floating outline");
    show_caret(&ws, cx, block, 0);
    let face = face_rank(cx, panel);
    let caret = caret_quads(cx);
    for (b, rank) in &caret {
        assert!(
            !(b.intersects(&panel) && *rank > face),
            "a caret at {b:?} is painted over the outline panel {panel:?} (rank {rank:?} over {face:?})"
        );
    }
}

#[gpui::test]
fn the_block_handle_under_the_floating_outline_is_under_it(cx: &mut TestAppContext) {
    let (ws, cx, panel) = floating_outline(cx);
    let covered = under(&ws, cx, panel);
    let block = *covered
        .first()
        .expect("some text lies under the floating outline");
    // a hover left from before the pointer went onto the panel (which blocks the mouse)
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.hover = Some(block);
            e.typing = false;
            cx.notify();
        });
    });
    draw(cx, &ws, WINDOW);
    let handle = cx
        .debug_bounds("block-handle")
        .expect("the hovered block shows its handle");
    let at = handle.center();
    assert!(
        panel.contains(&at),
        "the handle {handle:?} sits under {panel:?}"
    );
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, WINDOW);
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.menu.is_none(),
            "a press on the outline panel reached the handle painted over it"
        );
    });
}

#[gpui::test]
fn a_caret_scrolled_out_of_the_page_is_not_painted_over_the_top_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_note(cx, false);
    let blocks = text_blocks(&ws, cx);
    let block = blocks[1].0;
    show_caret(&ws, cx, block, 0);
    let view = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .viewport_bounds()
    });
    assert!(
        !caret_quads(cx).is_empty(),
        "the caret is drawn while its line is in view"
    );
    // scroll its line up under the top bar
    let y = caret_point(&ws, cx, block, 0).y;
    let by = f32::from(y - view.top()) + 30.;
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(by));
            cx.notify();
        });
    });
    draw(cx, &ws, WINDOW);
    for (b, _) in caret_quads(cx) {
        assert!(
            b.top() >= view.top() - px(0.5) && b.bottom() <= view.bottom() + px(0.5),
            "a caret at {b:?} is painted outside the page {view:?}, over the bar above it"
        );
    }
}
