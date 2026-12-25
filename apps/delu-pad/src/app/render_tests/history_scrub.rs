//! History scrub: dragging the drawer
//! track blends the two neighbouring versions in the preview page. These
//! tests drive `Workspace::scrub_to`/`scrub_release` directly (the phone
//! test drives the track widget itself) and read the blend back through the
//! editor's morph state and the glyph probe's painted places.

use super::{draw, open_with_text};
use crate::design::motion::{Level, set_test_level};
use gpui::TestAppContext;

/// A document from a fixture's Markdown (title line, then the body as
/// written: paragraphs, tables, fenced code), through the same parser the
/// store snapshots parse with.
pub(super) fn fixture_doc(markdown: &str) -> delu_doc::model::Document {
    let title = markdown
        .lines()
        .next()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
        .to_string();
    crate::markdown::parse_file(markdown, &title, None)
}
/// A note with `old` saved as v1, then `new` swapped in and saved as v2.
/// Returns (id, v1 name, v2 name). History is opened (previewing v2).
pub(super) fn two_versions<'a>(
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &'a mut gpui::VisualTestContext,
    String,
    String,
    String,
) {
    let (ws, cx) = open_with_text(cx, old);
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (1280., 800.));
    // Both versions go through the same doc path (store save + editor
    // receive): a raw-markdown v1 beside an XML v2 parses with different
    // heading rows and the pair classification this suite tests breaks.
    let old_doc = fixture_doc(old);
    ws.update(cx, |w, _| {
        w.store
            .save(&w.store.key(&id), &old_doc)
            .expect("the old text saves");
    });
    // The store save snapshotted the seed markdown: drop that version so
    // the explicit v1 below is the first.
    ws.update(cx, |w, _| {
        for v in w.store.versions(&w.store.key(&id)) {
            let _ = w.store.delete_version(&w.store.key(&id), &v.name);
        }
    });
    if let Some(ed) = ws.read_with(cx, |w, _| w.editor.clone()) {
        ed.update(cx, |e, cx| {
            e.receive_document(&crate::editor::core::Core::new(old_doc), cx);
        });
    }
    draw(cx, &ws, (1280., 800.));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("v1 saves"),
            "v1 is written"
        );
    });
    // Replace the document wholesale (typing over a select-all is IME
    // roulette in tests): write the new doc to the store and into the
    // editor, so the flush inside save_version_now keeps it.
    let doc = fixture_doc(new);
    ws.update(cx, |w, _| {
        w.store
            .save(&w.store.key(&id), &doc)
            .expect("the new text saves");
    });
    if let Some(ed) = ws.read_with(cx, |w, _| w.editor.clone()) {
        ed.update(cx, |e, cx| {
            e.receive_document(&crate::editor::core::Core::new(doc), cx);
        });
    }
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("v2 saves"),
            "v2 is written"
        );
    });
    let versions = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)));
    assert!(versions.len() >= 2, "at least two versions: {versions:?}");
    let v2 = versions[0].name.clone();
    let v1 = versions[1].name.clone();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open_history(&id, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    (ws, cx, id, v1, v2)
}

/// The painted x of the glyph at `byte` in block `tag` on the last frame
/// the probe saw.
fn glyph_x(tag: u64, byte: usize) -> Option<f32> {
    gpui::take_glyph_probe()
        .into_iter()
        .rev()
        .find(|(t, _, _, _, ix, _, _, _, _)| *t == tag && *ix == byte)
        .map(|(_, _, _, _, _, at, _, _, _)| f32::from(at.x))
}

fn morph_t(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) -> Option<f32> {
    let ed = ws.read_with(cx, |w, _| w.editor.clone())?;
    ed.read_with(cx, |e, _| e.scrub_morph.as_ref().map(|sm| sm.t))
}

/// The long paragraph block (the title block is short) — the changed block
/// in the two-version fixtures.
fn para_id(e: &crate::editor::view::Editor) -> crate::model::BlockId {
    e.core
        .doc
        .blocks
        .iter()
        .max_by_key(|b| b.text.plain_text().len())
        .expect("a paragraph block")
        .id
}

/// The morph how of the paragraph block in the editor's layout cache.
fn para_how(e: &crate::editor::view::Editor) -> Option<crate::editor::version_morph::How> {
    let bid = para_id(e);
    e.cache
        .borrow()
        .get(&bid)
        .and_then(|l| l.morph.as_ref().map(|m| m.block.how))
}

const OLD_PARA: &str = "# Title\n\nAlpha mill gate stood beside the river path in the \
early morning light while we walked slowly past the old stone bridge.\n";
const NEW_PARA: &str = "# Title\n\nBetabeta mill gate stood beside the river path in the \
early morning light while we walked slowly past the old stone bridge.\n";

/// Halfway between v1 and v2 the changed block blends: stayed words slide
/// (the probe sees `mill` move), the morph table reads Words, and the
/// drawer carries the compact track.
#[gpui::test]
fn scrubbing_halfway_blends_two_versions(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, OLD_PARA, NEW_PARA);
    let track = cx
        .debug_bounds("history-scrub-drawer")
        .expect("the drawer carries the track");
    assert_eq!(
        track.size.height,
        gpui::px(crate::design::SCRUBBER_H_COMPACT),
        "the desktop track is the mockup's compact track: {track:?}"
    );
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let mill = NEW_PARA
        .split("\n\n")
        .nth(1)
        .expect("the paragraph")
        .find("mill")
        .expect("mill in the paragraph");

    let x_at = |ws: &gpui::Entity<crate::app::Workspace>,
                cx: &mut gpui::VisualTestContext,
                pos: f32|
     -> f32 {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| w.scrub_to(pos, window, cx));
        });
        gpui::start_glyph_probe();
        draw(cx, ws, (1280., 800.));
        // The union doc re-parses per pair: read the block id it painted.
        let ed2 = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
        let bid = ed2.read_with(cx, |e, _| para_id(e));
        glyph_x(bid.0, mill).expect("mill is painted")
    };
    let x0 = x_at(&ws, cx, 0.0);
    let x_half = x_at(&ws, cx, 0.25);
    let x_end = x_at(&ws, cx, 0.49);
    assert!(
        x0 < x_half && x_half < x_end,
        "stayed words slide as t grows: {x0} < {x_half} < {x_end}"
    );
    assert!(
        (morph_t(&ws, cx).unwrap_or(-1.) - 0.98).abs() < 0.05,
        "the blend sits at the dragged t"
    );
    let how = ed.read_with(cx, |e, _| para_how(e));
    assert_eq!(
        how,
        Some(crate::editor::version_morph::How::Words),
        "a lightly changed paragraph blends word by word"
    );
    set_test_level(None);
}

/// Releasing settles on the nearer tick (within the settle's 160 ms) and
/// lands plain on that version; releasing the other way lands on the older.
#[gpui::test]
fn release_settles_on_the_nearest_version(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, v1, v2) = two_versions(cx, OLD_PARA, NEW_PARA);
    let settle_to = |ws: &gpui::Entity<crate::app::Workspace>,
                     cx: &mut gpui::VisualTestContext,
                     drag: f32,
                     release: f32| {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.scrub_to(drag, window, cx);
                w.scrub_release(release, window, cx);
            });
        });
        for _ in 0..24 {
            draw(cx, ws, (1280., 800.));
            if morph_t(ws, cx).is_none() {
                break;
            }
            crate::clock::advance(std::time::Duration::from_millis(25));
        }
        draw(cx, ws, (1280., 800.));
    };
    settle_to(&ws, cx, 0.3, 0.5);
    assert_eq!(
        ws.read_with(cx, |w, _| w.preview.as_ref().map(|p| p.name.clone())),
        Some(v2.clone()),
        "releasing nearer v2 lands on v2"
    );
    assert!(
        morph_t(&ws, cx).is_none(),
        "the blend is gone after landing"
    );
    settle_to(&ws, cx, 0.1, 0.0);
    assert_eq!(
        ws.read_with(cx, |w, _| w.preview.as_ref().map(|p| p.name.clone())),
        Some(v1.clone()),
        "releasing nearer v1 lands on v1"
    );
    set_test_level(None);
}

/// Motion Off: the scrubber still works, stepping between versions with no
/// blend at all.
#[gpui::test]
fn motion_off_steps_between_versions(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Off));
    let (ws, cx, _id, v1, v2) = two_versions(cx, OLD_PARA, NEW_PARA);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.2, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    assert!(morph_t(&ws, cx).is_none(), "Off never blends");
    assert_eq!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .and_then(|h| h.selected.clone())),
        Some(v1),
        "before the midpoint the page steps to the older version"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.4, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    assert!(morph_t(&ws, cx).is_none(), "Off never blends");
    assert_eq!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .and_then(|h| h.selected.clone())),
        Some(v2),
        "past the midpoint the page steps to the newer version"
    );
    set_test_level(None);
}

/// Gentle crossfades changed blocks whole instead of sliding words.
#[gpui::test]
fn gentle_crossfades_blocks(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Gentle));
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, OLD_PARA, NEW_PARA);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    assert!(morph_t(&ws, cx).is_some(), "the blend is up");
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let how = ed.read_with(cx, |e, _| para_how(e));
    assert_eq!(
        how,
        Some(crate::editor::version_morph::How::Crossfade),
        "Gentle crossfades the block"
    );
    set_test_level(None);
}

/// Right-to-left text crossfades (the glyph-flow eligibility rules).
#[gpui::test]
fn a_right_to_left_block_crossfades(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let old = "# Title\n\n\u{05e9}\u{05dc}\u{05d5}\u{05dd} \u{05e2}\u{05d5}\u{05dc}\u{05dd} \
               \u{05d1}\u{05d3}\u{05e8}\u{05da} \u{05d0}\u{05e8}\u{05d5}\u{05da} \u{05d0}\u{05d7}\u{05d3}.\n";
    let new = "# Title\n\n\u{05e9}\u{05dc}\u{05d5}\u{05dd} \u{05e2}\u{05d5}\u{05dc}\u{05dd} \
               \u{05d1}\u{05d3}\u{05e8}\u{05da} \u{05e9}\u{05e0}\u{05d9} \u{05d0}\u{05d7}\u{05d3} \u{05d2}\u{05dd}.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, old, new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let how = ed.read_with(cx, |e, _| para_how(e));
    assert_eq!(
        how,
        Some(crate::editor::version_morph::How::Crossfade),
        "an RTL block crossfades"
    );
    set_test_level(None);
}

/// A block whose words mostly changed crossfades rather than sliding.
#[gpui::test]
fn a_heavy_rewrite_crossfades(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let old = "# Title\n\none two three four five six seven eight nine ten.\n";
    let new = "# Title\n\nred green blue yellow purple orange silver golden copper iron.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, old, new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let how = ed.read_with(cx, |e, _| para_how(e));
    assert_eq!(
        how,
        Some(crate::editor::version_morph::How::Crossfade),
        "a heavy rewrite crossfades"
    );
    set_test_level(None);
}

/// The first visible block (the anchor) does not move while a block above
/// it grows during the blend.
#[gpui::test]
fn the_anchor_block_stays_put(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let filler = |tag: &str| -> String {
        format!(
            "{tag} keeps walking beside the river while the morning light \
             climbs over the mill roofs and the swallows cut low over the water.\n"
        )
    };
    let mut old = String::from("# Title\n\n");
    let mut new = String::from("# Title\n\n");
    for i in 0..12 {
        old.push_str(&filler(&format!("Paragraph {i} marker{i}")));
        old.push('\n');
        // Paragraph 1 grows by a line in the newer version.
        if i == 1 {
            new.push_str(&filler(&format!("Paragraph {i} marker{i}")));
            new.push_str("An extra sentence arrives here to make this paragraph wrap one line further down the page than before.\n");
        } else {
            new.push_str(&filler(&format!("Paragraph {i} marker{i}")));
        }
        new.push('\n');
    }
    let old_anchor_text = "Paragraph 8 marker8";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, &old, &new);
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    // Scroll so paragraph 8 is the first visible block.
    let anchor_y = |ws: &gpui::Entity<crate::app::Workspace>,
                    cx: &mut gpui::VisualTestContext|
     -> Option<f32> {
        let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
        let (bid, byte) = ed.read_with(cx, |e, _| {
            let b = e
                .core
                .doc
                .blocks
                .iter()
                .find(|b| b.text.plain_text().starts_with("Paragraph 8"))
                .expect("the anchor paragraph");
            (
                b.id,
                b.text.plain_text().find("marker8").expect("the marker"),
            )
        });
        gpui::start_glyph_probe();
        draw(cx, ws, (1280., 800.));
        let ys: Vec<f32> = gpui::take_glyph_probe()
            .into_iter()
            .filter(|(t, _, _, _, ix, _, _, _, _)| *t == bid.0 && *ix >= byte && *ix < byte + 7)
            .map(|(_, _, _, _, _, at, _, _, _)| f32::from(at.y))
            .collect();
        ys.into_iter().next()
    };
    // Measure heights first (a draw), then scroll so paragraph 8 (item 9:
    // the header item first, then one item per paragraph) is first visible.
    draw(cx, &ws, (1280., 800.));
    ed.update(cx, |e, _| {
        e.page.scroll_to(gpui::ListOffset {
            item_ix: 9,
            offset_in_item: gpui::px(0.),
        });
    });
    draw(cx, &ws, (1280., 800.));
    let before = anchor_y(&ws, cx).expect("paragraph 8 is first visible");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let during = anchor_y(&ws, cx).expect("the anchor stays painted");
    assert!(
        (during - before).abs() < 1.5,
        "the anchor block stays put while the blend runs: {before} -> {during}"
    );
    let _ = old_anchor_text;
    set_test_level(None);
}

/// At rest (settled) and after the drawer closes, no blend state remains.
#[gpui::test]
fn nothing_is_drawn_at_rest(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, OLD_PARA, NEW_PARA);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.scrub_to(0.25, window, cx);
            w.scrub_release(0.25, window, cx);
        });
    });
    for _ in 0..24 {
        draw(cx, &ws, (1280., 800.));
        if morph_t(&ws, cx).is_none() {
            break;
        }
        crate::clock::advance(std::time::Duration::from_millis(25));
    }
    assert!(morph_t(&ws, cx).is_none(), "settled: no blend at rest");
    assert!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .expect("history")
            .scrub_pair
            .is_none()),
        "settled: the pair is dropped"
    );
    ws.update(cx, |w, cx| w.close_history(cx));
    draw(cx, &ws, (1280., 800.));
    assert!(
        ws.read_with(cx, |w, _| w.history.is_none()),
        "closing frees the drawer state"
    );
    assert!(morph_t(&ws, cx).is_none(), "closing frees the tables");
    set_test_level(None);
}

/// A warm scrub frame only moves the blend: the tables and the older side's shaped lines are
/// built once for the pair of versions, never again per frame.
#[gpui::test]
fn a_warm_scrub_frame_rebuilds_nothing(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let para = |tag: &str, extra: &str| -> String {
        format!(
            "{tag} one two three four five six seven eight nine ten eleven twelve \
             thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty{extra}.\n"
        )
    };
    let mut old = String::from("# Title\n\n");
    let mut new = String::from("# Title\n\n");
    for i in 0..40 {
        old.push_str(&para(&format!("Paragraph{i}"), ""));
        old.push('\n');
        let extra = if i % 4 == 0 {
            " plus a few more words here"
        } else {
            ""
        };
        new.push_str(&para(&format!("Paragraph{i}"), extra));
        new.push('\n');
    }
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, &old, &new);
    // Warm the tables (first frame shapes both sides of the changed blocks).
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let tables = |cx: &mut gpui::VisualTestContext| {
        ed.read_with(cx, |e, _| {
            e.cache
                .borrow()
                .iter()
                .filter_map(|(id, l)| Some((*id, l.morph.clone()?)))
                .collect::<std::collections::HashMap<_, _>>()
        })
    };
    let warm = tables(cx);
    assert!(!warm.is_empty(), "the changed paragraph on screen blends");
    for step in 0..20 {
        let pos = 0.2 + (step as f32) * 0.004;
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| w.scrub_to(pos, window, cx));
        });
        super::plain_frame(cx);
        let now = tables(cx);
        assert_eq!(now.len(), warm.len(), "step {step}");
        for (id, table) in &now {
            assert!(
                warm.get(id)
                    .is_some_and(|first| std::rc::Rc::ptr_eq(first, table)),
                "step {step}: block {id:?} was built again"
            );
        }
    }
    set_test_level(None);
}

/// The id of the first block of `kind_text` holding `needle` (a table cell
/// block, a code block), in the editor's current doc.
fn block_with(e: &crate::editor::view::Editor, needle: &str) -> Option<crate::model::BlockId> {
    fn walk(b: &delu_doc::model::Block, needle: &str) -> Option<crate::model::BlockId> {
        if b.text.plain_text().contains(needle) {
            return Some(b.id);
        }
        // Table cells are not children; their blocks live in the table data.
        if let delu_doc::model::BlockKind::Table(t) = &b.kind {
            for row in &t.rows {
                for cell in row {
                    for cb in &cell.blocks {
                        if let Some(id) = walk(cb, needle) {
                            return Some(id);
                        }
                    }
                }
            }
        }
        b.children.iter().find_map(|c| walk(c, needle))
    }
    e.core.doc.blocks.iter().find_map(|b| walk(b, needle))
}

/// A changed table crossfades whole (spec section 1.2): the older table
/// paints over the newer at complementary alpha — both cell texts reach
/// the glyph probe mid-blend, under their own block tags.
#[gpui::test]
fn a_table_crossfades_whole(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let old = "# Title\n\nIntro paragraph stays here for context lines.\n\n\
               | Name | Count |\n|---|---|\n| one alpha end | 1 |\n| rows | 2 |\n";
    let new = "# Title\n\nIntro paragraph stays here for context lines.\n\n\
               | Name | Count |\n|---|---|\n| one beta beta end | 1 |\n| rows | 2 |\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, old, new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let (table_id, whole) = ed.read_with(cx, |e, _| {
        let sm = e.scrub_morph.as_ref().expect("blend is up");
        let tid = e
            .core
            .doc
            .blocks
            .iter()
            .find(|b| matches!(b.kind, delu_doc::model::BlockKind::Table(_)))
            .map(|b| b.id)
            .expect("the table block");
        (tid, sm.whole.get(&tid).cloned())
    });
    let old_cell = match &whole {
        Some(crate::editor::view::WholeScrub::Crossfade(old)) => {
            let txt = format!("{old:?}");
            assert!(txt.contains("alpha"), "the older table is carried: {txt}");
            block_with_in(old, "alpha")
        }
        other => panic!("a changed table crossfades whole, got {other:?}"),
    };
    let new_cell = ed
        .read_with(cx, |e, _| block_with(e, "beta"))
        .expect("the new cell");
    gpui::start_glyph_probe();
    draw(cx, &ws, (1280., 800.));
    let probe = gpui::take_glyph_probe();
    let painted = |tag: u64| {
        probe
            .iter()
            .any(|(t, _, _, _, ix, _, _, _, _)| *t == tag && *ix == 0)
    };
    assert!(
        painted(old_cell.0) && painted(new_cell.0),
        "both tables paint mid-blend (old cell {old_cell:?}, new cell {new_cell:?})"
    );
    let _ = table_id;
    set_test_level(None);
}

fn block_with_in(b: &delu_doc::model::Block, needle: &str) -> crate::model::BlockId {
    fn walk(b: &delu_doc::model::Block, needle: &str) -> Option<crate::model::BlockId> {
        if b.text.plain_text().contains(needle) {
            return Some(b.id);
        }
        // Table cells are not children; their blocks live in the table data.
        if let delu_doc::model::BlockKind::Table(t) = &b.kind {
            for row in &t.rows {
                for cell in row {
                    for cb in &cell.blocks {
                        if let Some(id) = walk(cb, needle) {
                            return Some(id);
                        }
                    }
                }
            }
        }
        b.children.iter().find_map(|c| walk(c, needle))
    }
    walk(b, needle).expect("a block holding the needle")
}

/// A paragraph with an inline object (an equation) crossfades whole
/// instead of blending word by word.
#[gpui::test]
fn an_inline_object_block_crossfades_whole(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    // Hand-built docs: a real inline equation object (U+FFFC run), which
    // Markdown text alone does not produce.
    fn eq_doc(word: &str) -> delu_doc::model::Document {
        use delu_doc::model::{
            Block, BlockKind, Document, Inline, InlineKind, Marks, RichText, Run,
        };
        let suffix = format!(" {word} follows after it.");
        let text = format!("Before the equation \u{fffc}{suffix}");
        let runs = vec![
            Run {
                len: 20,
                marks: Marks::default(),
            },
            Run {
                len: 3,
                marks: Marks {
                    inline: Some(Inline {
                        kind: InlineKind::Equation("x^2".to_string()),
                        xml: "<latex>x^2</latex>".to_string(),
                    }),
                    ..Default::default()
                },
            },
            Run {
                len: suffix.len(),
                marks: Marks::default(),
            },
        ];
        Document {
            front: None,
            title: RichText::plain("Title".to_string()),
            icon: None,
            cover: None,
            blocks: vec![Block::new(BlockKind::Text, RichText { text, runs })],
        }
    }
    let (ws, cx) = open_with_text(cx, "# Title\n\nseed\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (1280., 800.));
    for word in ["alpha", "beta"] {
        let doc = eq_doc(word);
        ws.update(cx, |w, _| {
            w.store
                .save(&w.store.key(&id), &doc)
                .expect("the doc saves");
        });
        if let Some(ed) = ws.read_with(cx, |w, _| w.editor.clone()) {
            ed.update(cx, |e, cx| {
                e.receive_document(&crate::editor::core::Core::new(doc), cx);
            });
        }
        if word == "alpha" {
            ws.update(cx, |w, _| {
                for v in w.store.versions(&w.store.key(&id)) {
                    let _ = w.store.delete_version(&w.store.key(&id), &v.name);
                }
            });
        }
        ws.update(cx, |w, _| {
            assert!(
                w.store
                    .save_version_now(&w.store.key(&id))
                    .expect("the version saves"),
                "a version is written for {word}"
            );
        });
    }
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open_history(&id, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let (in_entries, in_whole) = ed.read_with(cx, |e, _| {
        let bid = block_with(e, "follows after it").expect("the paragraph");
        let sm = e.scrub_morph.as_ref().expect("blend is up");
        (sm.entries.contains_key(&bid), sm.whole.contains_key(&bid))
    });
    assert!(!in_entries, "an inline-object block has no word morph");
    assert!(in_whole, "an inline-object block crossfades whole");
    set_test_level(None);
}

/// A changed code block crossfades whole at Playful (never word-blends).
#[gpui::test]
fn a_code_block_crossfades(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let old = "# Title\n\n```rust\nlet alpha = one;\nlet rows = two;\n```\n";
    let new = "# Title\n\n```rust\nlet beta = one;\nlet rows = two;\n```\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, old, new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.scrub_to(0.25, window, cx));
    });
    gpui::start_glyph_probe();
    draw(cx, &ws, (1280., 800.));
    let probe = gpui::take_glyph_probe();
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let bid = ed
        .read_with(cx, |e, _| block_with(e, "beta"))
        .expect("the code block");
    // "let alpha = one;" is one byte longer than "let beta = one;", so byte 15 is only in the
    // older code. Mid-blend both versions of both lines are drawn: four first letters for it.
    let drawn = |byte: usize| probe.iter().filter(|g| g.0 == bid.0 && g.4 == byte).count();
    assert!(drawn(15) > 0, "the older code is drawn mid-blend");
    assert_eq!(drawn(0), 4 * drawn(15), "beside the newer");
    set_test_level(None);
}
