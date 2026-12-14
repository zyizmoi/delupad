//! Overlapping reader marks (a highlight under an annotation underline) must
//! never shuffle the paragraph's glyphs: the words on screen are the user's
//! text, in source order, whatever decorations sit over them.

use super::{body_text, draw, open_with_text, painted_glyphs_at, text_block};
use crate::delu_reader::marks::Mark;
use delu_annot::Kind;
use gpui::{TestAppContext, VisualTestContext};
use std::ops::Range;

const PARAGRAPH: &str = "I have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings. It has furniture, or it ought to. It has a door at each end. And like any room, you can tell within a few seconds of walking in whether you are welcome.";

/// The glyph byte indices in reading order (top row first, left to right
/// within a row) must strictly increase: any shuffle puts a later byte
/// before an earlier one.
fn glyph_indices_in_reading_order(glyphs: &[(usize, gpui::Bounds<gpui::Pixels>)]) -> Vec<usize> {
    let mut placed: Vec<(f32, f32, usize)> = glyphs
        .iter()
        .map(|(index, b)| (f32::from(b.origin.y), f32::from(b.origin.x), *index))
        .collect();
    placed.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    placed.into_iter().map(|(_, _, index)| index).collect()
}

fn set_marks(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    marks: Vec<Mark>,
) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(block.0, marks);
            cx.notify();
        });
    });
}

fn mark(ann: &str, kind: Kind, range: Range<usize>) -> Mark {
    Mark {
        ann: ann.to_owned(),
        quote: PARAGRAPH[range.clone()].to_owned(),
        range,
        kind,
        at: 0,
        uncertain: false,
    }
}

#[gpui::test]
fn overlapping_marks_never_shuffle_the_paragraph_glyphs(cx: &mut TestAppContext) {
    let note = format!("# A street is a room without a ceiling\n\n{PARAGRAPH}\n");
    let (ws, cx) = open_with_text(cx, &note);
    let (block, _) = text_block(&ws, cx);
    assert_eq!(body_text(&ws, cx, block), PARAGRAPH, "the stored text");

    let find = |s: &str| {
        let at = PARAGRAPH.find(s).expect("phrase in the paragraph");
        at..at + s.len()
    };
    let highlight = find("street is a room without a ceiling");
    let shapes: Vec<(&str, Vec<Mark>)> = vec![
        (
            "partial right: the underline starts inside the highlight",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark(
                    "contra",
                    Kind::Contradiction,
                    find("a ceiling. It has walls, which are the fronts of the buildings."),
                ),
            ],
        ),
        (
            "partial left: the underline ends inside the highlight",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark(
                    "contra",
                    Kind::Contradiction,
                    find("I have started to think that a street is a room"),
                ),
            ],
        ),
        (
            "nested: the underline contains the highlight",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark(
                    "contra",
                    Kind::Contradiction,
                    find(
                        "a street is a room without a ceiling. It has walls, which are the fronts of the buildings.",
                    ),
                ),
            ],
        ),
        (
            "nested the other way: the highlight contains the underline",
            vec![
                mark(
                    "hl",
                    Kind::Highlight,
                    find(
                        "a street is a room without a ceiling. It has walls, which are the fronts of the buildings.",
                    ),
                ),
                mark("contra", Kind::Contradiction, find("without a ceiling")),
            ],
        ),
        (
            "identical ranges",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark("contra", Kind::Contradiction, highlight.clone()),
            ],
        ),
        (
            "adjacent ranges, as in the garbled screenshot",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark(
                    "contra",
                    Kind::Contradiction,
                    find("It has walls, which are the fronts of the buildings."),
                ),
            ],
        ),
        (
            "three layers",
            vec![
                mark("hl", Kind::Highlight, highlight.clone()),
                mark(
                    "contra",
                    Kind::Contradiction,
                    find("a ceiling. It has walls, which are the fronts of the buildings."),
                ),
                mark(
                    "note",
                    Kind::Comment,
                    find("room without a ceiling. It has walls"),
                ),
            ],
        ),
    ];

    for (shape, marks) in &shapes {
        set_marks(&ws, cx, block, marks.clone());
        for size in [(390., 844.), (1280., 900.)] {
            crate::editor::text::deco_probe::start();
            let glyphs = painted_glyphs_at(&ws, cx, block, size);
            let deco = crate::editor::text::deco_probe::take();
            assert!(
                !glyphs.is_empty(),
                "{shape}: the paragraph painted at {size:?}"
            );
            let order = glyph_indices_in_reading_order(&glyphs);
            assert!(
                order.windows(2).all(|w| w[0] < w[1]),
                "{shape} at {size:?}: glyph bytes shuffle out of source order: {order:?}"
            );
            for m in marks.iter().filter(|m| m.kind == Kind::Contradiction) {
                assert!(
                    deco.iter().any(|(id, kind, range, _, _)| {
                        *id == block.0
                            && *kind == "mark"
                            && range.start < m.range.end
                            && m.range.start < range.end
                    }),
                    "{shape} at {size:?}: the contradiction underline painted over {:?}",
                    m.range
                );
            }
        }
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            body_text(&ws, cx, block),
            PARAGRAPH,
            "{shape}: the stored document is untouched"
        );
    }
}

/// A mark whose stored offsets no longer hold its quote (the text moved under
/// it, as in a stale saved copy) must drop at paint, never paint on other
/// words — and never disturb the glyph order or the stored text. Random
/// overlapping ranges (reader marks are app-level, so the fuzz-style loop
/// lives here rather than in delu-doc's editor fuzz, which drives inline
/// marks) must likewise leave the paragraph reading in source order.
#[gpui::test]
fn stale_and_random_marks_never_shuffle_the_paragraph(cx: &mut TestAppContext) {
    let note = format!("# A street is a room without a ceiling\n\n{PARAGRAPH}\n");
    let (ws, cx) = open_with_text(cx, &note);
    let (block, _) = text_block(&ws, cx);
    let find = |s: &str| {
        let at = PARAGRAPH.find(s).expect("phrase in the paragraph");
        at..at + s.len()
    };
    let check_order =
        |ws: &gpui::Entity<crate::app::Workspace>, cx: &mut VisualTestContext, what: &str| {
            let glyphs = painted_glyphs_at(ws, cx, block, (390., 844.));
            assert!(!glyphs.is_empty(), "{what}: the paragraph painted");
            let order = glyph_indices_in_reading_order(&glyphs);
            assert!(
                order.windows(2).all(|w| w[0] < w[1]),
                "{what}: glyph bytes shuffle out of source order: {order:?}"
            );
            assert_eq!(body_text(ws, cx, block), PARAGRAPH, "{what}: stored text");
        };

    // Stale range: the quote sits at the true place, the range ten bytes on.
    let truth = find("street is a room without a ceiling");
    let shifted = truth.start + 10..truth.end + 10;
    set_marks(
        &ws,
        cx,
        block,
        vec![Mark {
            ann: "stale".into(),
            range: shifted.clone(),
            kind: Kind::Contradiction,
            quote: PARAGRAPH[truth].to_owned(),
            at: 0,
            uncertain: false,
        }],
    );
    crate::editor::text::deco_probe::start();
    check_order(&ws, cx, "stale-shifted range");
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .all(|(id, kind, range, _, _)| *id != block.0 || *kind != "mark" || *range != shifted),
        "a stale-offset mark never paints: {deco:?}"
    );

    // Absent quote: the words changed under the mark (a split quote).
    let truth = find("It has walls, which are the fronts of the buildings.");
    set_marks(
        &ws,
        cx,
        block,
        vec![Mark {
            ann: "gone".into(),
            range: truth.clone(),
            kind: Kind::Contradiction,
            quote: "It has walls, which are the fronts of the street".to_owned(),
            at: 0,
            uncertain: false,
        }],
    );
    crate::editor::text::deco_probe::start();
    check_order(&ws, cx, "absent quote");
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .all(|(id, kind, range, _, _)| *id != block.0 || *kind != "mark" || *range != truth),
        "a mark whose quote is gone never paints: {deco:?}"
    );

    // Random overlapping ranges, deterministic seed (xorshift64*).
    let mut state: u64 = 0x5eed_1234_5678_9abc;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    for round in 0..10 {
        let spans: Vec<Range<usize>> = (0..3)
            .map(|_| {
                let a = (next() as usize) % PARAGRAPH.len();
                let b = (next() as usize) % PARAGRAPH.len();
                a.min(b)..a.max(b).min(PARAGRAPH.len())
            })
            .filter(|r| !r.is_empty())
            .collect();
        if spans.is_empty() {
            continue;
        }
        let kinds = [Kind::Highlight, Kind::Contradiction, Kind::Comment];
        let marks: Vec<Mark> = spans
            .iter()
            .enumerate()
            .map(|(i, r)| mark(&format!("r{round}-{i}"), kinds[i % 3], r.clone()))
            .collect();
        set_marks(&ws, cx, block, marks);
        check_order(&ws, cx, &format!("random round {round}: {spans:?}"));
    }
}
