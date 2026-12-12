//! Title travels (docs/plans/title-travels.md slices 1-3): a sidebar/tablet/web row
//! open glides a copy of the title from the row to the page over `--dur-medium` on
//! `ease_move`, Playful only, behind its switch; the note is typable on frame 0 and
//! the window is idle once it lands. The clock is held with `motion::freeze` and the
//! editor's own title glyphs are read with the 0126 probe (the overlay copy paints
//! transformed glyphs, which the probe records with their matrix too).

use super::{draw, frame, open_files};
use gpui::{TestAppContext, VisualTestContext, px};

const SIZE: (f32, f32) = (1440., 900.);
const TITLE_TAG: u64 = delu_doc::editor::core::TITLE.0;

fn two_notes(
    cx: &mut TestAppContext,
) -> (gpui::Entity<crate::app::Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Alpha".into(), "# Alpha\n\nFirst body words here.\n".into()),
            (
                "Beta title travels far".into(),
                "# Beta title travels far\n\nSecond body words here.\n".into(),
            ),
        ],
    );
    ws.update(cx, |w, _| {
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, SIZE);
    open_alpha_first(&ws, cx);
    (ws, cx)
}

/// The temp library may open either note first (sort order); make Alpha the open
/// one (under Off, so the click itself never travels), so a later click on another
/// row is a real open. A click on the already-open Alpha is a no-op either way.
pub(super) fn open_alpha_first(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut VisualTestContext,
) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (_, box_) = row_box(ws, cx, "Alpha");
    click_row(cx, box_);
    draw(cx, ws, SIZE);
    crate::design::motion::set_test_level(None);
}

/// The recorded label box of the row showing `text`.
pub(super) fn row_box(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &VisualTestContext,
    text: &str,
) -> (String, gpui::Bounds<gpui::Pixels>) {
    ws.read_with(cx, |w, _| {
        let labels = w.title_labels.borrow();
        labels
            .iter()
            .find(|(_, (_, t, _))| t == text)
            .map(|(id, (b, _, _))| (id.clone(), *b))
            .unwrap_or_else(|| {
                panic!(
                    "row showing {text:?} was recorded; recorded: {:?}",
                    labels
                        .values()
                        .map(|(_, t, _)| t.clone())
                        .collect::<Vec<_>>()
                )
            })
    })
}

pub(super) fn click_row(cx: &mut VisualTestContext, bounds: gpui::Bounds<gpui::Pixels>) {
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

pub(super) fn travelling(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &VisualTestContext,
) -> Option<String> {
    ws.read_with(cx, |w, cx| {
        let note = w.title_travel.as_ref().map(|t| t.note.clone());
        let editor = w
            .editor
            .as_ref()
            .is_some_and(|e| e.read(cx).title_travel.is_some());
        assert_eq!(note.is_some(), editor, "workspace and editor agree");
        note
    })
}

/// Byte indices of title glyphs the editor itself painted on one frame. The
/// title's probe tag is 0, which untagged text also carries, so keep only the
/// glyphs inside the title's own laid-out bounds (as `assert_title_full_ink` does).
pub(super) fn title_glyphs(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<usize> {
    let title_at = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .cache
                .borrow()
                .get(&delu_doc::editor::core::TITLE)
                .map(|l| l.bounds)
        })
        .expect("the title is laid out");
    gpui::start_glyph_probe();
    frame(ws, cx);
    gpui::take_glyph_probe()
        .into_iter()
        .filter(|(tag, _, _, _, index, origin, advance, lh, matrix)| {
            *tag == TITLE_TAG
                && *index != usize::MAX
                && *matrix == gpui::TransformationMatrix::unit()
                && origin.x >= title_at.origin.x
                && origin.y >= title_at.origin.y
                && origin.y < title_at.bottom()
                && *advance > gpui::px(0.)
                && *lh > gpui::px(0.)
        })
        .map(|(_, _, _, _, index, _, _, _, _)| index)
        .collect()
}

/// Byte indices of the travelling copy's glyphs on one frame: probe entries whose
/// matrix is not the unit matrix (the overlay paints transformed; the editor's own
/// title paints at the unit matrix).
pub(super) fn overlay_glyphs(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<usize> {
    gpui::start_glyph_probe();
    frame(ws, cx);
    gpui::take_glyph_probe()
        .into_iter()
        .filter(|(_, _, _, _, index, _, _, _, matrix)| {
            *index != usize::MAX && *matrix != gpui::TransformationMatrix::unit()
        })
        .map(|(_, _, _, _, index, _, _, _, _)| index)
        .collect()
}

pub(super) fn playful(_cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
}

pub(super) fn unfreeze() {
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

/// The opening travel: the editor paints no title glyphs while the copy flies, the
/// note is the one clicked, and at 240 ms the title is simply there and idle.
#[gpui::test]
fn a_sidebar_open_carries_the_title_to_the_page(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (beta, box_) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(beta.clone()),
        "the clicked note opened"
    );
    assert_eq!(travelling(&ws, cx), Some(beta.clone()), "the travel runs");
    assert!(
        title_glyphs(&ws, cx).is_empty(),
        "the editor hides the travelling title at t=0"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(120)));
    assert_eq!(travelling(&ws, cx), Some(beta.clone()));
    assert!(
        title_glyphs(&ws, cx).is_empty(),
        "mid-travel the editor still paints no title (hidden prefix, late fade not begun)"
    );
    assert!(
        !overlay_glyphs(&ws, cx).is_empty(),
        "mid-travel the overlay copy paints transformed glyphs"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    let landed = title_glyphs(&ws, cx);
    assert!(
        landed.len() >= 10,
        "at 240 ms the editor paints its own title: {landed:?}"
    );
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None, "the travel ended at landing");
    // Idle: the overlay is gone and paints nothing on later frames (the shell's
    // own caret-blink frames are the test platform's perpetual 8, travel or not).
    assert!(
        overlay_glyphs(&ws, cx).is_empty(),
        "no transformed glyphs paint after the travel ends"
    );
    assert_eq!(travelling(&ws, cx), None);
    unfreeze();
}

/// The key goes to the note on the first frame: typing over the title ends the
/// travel at once and the letter lands.
#[gpui::test]
fn the_note_is_typable_on_the_first_frame(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (_, box_) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert!(travelling(&ws, cx).is_some());
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    // The key went to the note at once (the body took it; the title is unchanged,
    // so the travel itself is undisturbed).
    let body = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .blocks
            .first()
            .map(|b| b.text.text.clone())
            .unwrap_or_default()
    });
    assert!(body.contains('x'), "the key landed in the note: {body:?}");
    assert!(
        travelling(&ws, cx).is_some(),
        "typing in the body does not end the travel"
    );
    // In the title, a typed change ends it at once and the letter lands.
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |e, cx| {
                use delu_doc::editor::core::{Pos, Selection, TITLE};
                let end = e.core.doc.title.text.len();
                e.core.sel = Selection::caret(Pos::new(TITLE, end));
                cx.notify();
            });
        }
    });
    cx.simulate_keystrokes("y");
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    let title = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .title
            .text
            .clone()
    });
    assert!(
        title.contains('y'),
        "the key landed in the title: {title:?}"
    );
    assert_eq!(
        travelling(&ws, cx),
        None,
        "typing in the title ends the travel"
    );
    unfreeze();
}

#[gpui::test]
fn motion_off_and_gentle_open_with_no_travel(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    for level in [
        crate::design::motion::Level::Off,
        crate::design::motion::Level::Gentle,
    ] {
        crate::design::motion::set_test_level(Some(level));
        crate::design::motion::freeze(Some(std::time::Duration::ZERO));
        let (_, box_) = row_box(&ws, cx, "Beta title travels far");
        click_row(cx, box_);
        draw(cx, &ws, SIZE);
        assert_eq!(travelling(&ws, cx), None, "{level:?} never travels");
        assert!(
            !title_glyphs(&ws, cx).is_empty(),
            "{level:?} paints the title at once"
        );
        // Back to Alpha for the next level, still under this level (a row open).
        let (_, abox) = row_box(&ws, cx, "Alpha");
        click_row(cx, abox);
        draw(cx, &ws, SIZE);
        assert_eq!(travelling(&ws, cx), None);
    }
    unfreeze();
}

#[gpui::test]
fn the_switch_turns_it_off(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.title_travel = "off".into(), cx)
    });
    let (_, box_) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None, "the switch off means no travel");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.title_travel = String::new(), cx)
    });
    unfreeze();
}

#[gpui::test]
fn back_and_forward_never_travel(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (_, box_) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert!(travelling(&ws, cx).is_some());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.go(crate::nav_history::Dir::Back, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None, "Back never sets a seed");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.go(crate::nav_history::Dir::Forward, window, cx)
        });
    });
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None, "Forward never sets a seed");
    unfreeze();
}

#[gpui::test]
fn emoji_rtl_and_untitled_titles_fade_instead(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Alpha".into(), "# Alpha\n\nFirst body words.\n".into()),
            ("Hi 💡 there".into(), "# Hi 💡 there\n\nBody.\n".into()),
            ("שלום עולם".into(), "# שלום עולם\n\nBody.\n".into()),
            ("Untitled".into(), "# \n\nFirst words of the body.\n".into()),
        ],
    );
    ws.update(cx, |w, _| {
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, SIZE);
    open_alpha_first(&ws, cx);
    playful(cx);
    for label in ["Hi 💡 there", "שלום עולם"] {
        let (_, box_) = row_box(&ws, cx, label);
        click_row(cx, box_);
        draw(cx, &ws, SIZE);
        assert_eq!(
            travelling(&ws, cx),
            None,
            "{label:?} falls back to the fade"
        );
        let (_, abox) = row_box(&ws, cx, "Alpha");
        click_row(cx, abox);
        draw(cx, &ws, SIZE);
        crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    }
    // Untitled: the title is empty (the row label is the file stem here).
    let (_, box_) = row_box(&ws, cx, "Untitled");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), None, "an untitled note never travels");
    unfreeze();
}

#[gpui::test]
fn a_second_open_ends_the_first_travel(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (beta, bbox) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, bbox);
    draw(cx, &ws, SIZE);
    assert_eq!(travelling(&ws, cx), Some(beta.clone()));
    let (alpha, abox) = row_box(&ws, cx, "Alpha");
    click_row(cx, abox);
    draw(cx, &ws, SIZE);
    assert_ne!(travelling(&ws, cx), Some(beta), "the first travel ended");
    assert_eq!(
        travelling(&ws, cx),
        Some(alpha),
        "the second open travels from its own row"
    );
    unfreeze();
}

#[gpui::test]
fn a_resize_ends_the_travel(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (_, bbox) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, bbox);
    draw(cx, &ws, SIZE);
    assert!(travelling(&ws, cx).is_some());
    cx.simulate_resize(gpui::size(px(1000.), px(900.)));
    draw(cx, &ws, (1000., 900.));
    assert_eq!(travelling(&ws, cx), None, "a resize ends the travel");
    assert!(
        !title_glyphs(&ws, cx).is_empty(),
        "the title is drawn in place after the resize"
    );
    unfreeze();
}

#[gpui::test]
fn a_long_title_carries_what_the_row_showed(cx: &mut TestAppContext) {
    let long = "A very long title that will not fit inside the narrow sidebar row at all";
    let (ws, cx) = open_files(
        cx,
        &[
            ("Alpha".into(), "# Alpha\n\nFirst body words.\n".into()),
            (long.to_string(), format!("# {long}\n\nBody.\n")),
        ],
    );
    ws.update(cx, |w, _| {
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, SIZE);
    open_alpha_first(&ws, cx);
    playful(cx);
    // The row shows the title truncated; its recorded label shows the ellipsis form
    // only in the seed, so find the row by its recorded full label text.
    let (id, box_) = row_box(&ws, cx, long);
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    let bytes = ws
        .read_with(cx, |w, _| w.title_travel.as_ref().map(|t| t.bytes))
        .expect("the long title travels");
    assert!(
        bytes < long.len(),
        "only the shown clusters travel ({bytes} of {})",
        long.len()
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id),
        "the long note opened"
    );
    // Late in the travel the hidden prefix is still hidden and the rest has faded in.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(210)));
    let painted = title_glyphs(&ws, cx);
    assert!(
        painted.iter().all(|i| *i >= bytes),
        "hidden prefix glyphs stayed hidden: {painted:?} (bytes {bytes})"
    );
    assert!(
        painted.iter().any(|i| *i >= bytes),
        "the rest of line 1 faded in at its place: {painted:?}"
    );
    unfreeze();
}

/// The travel frame's cost, measured and asserted against its budget below (debug
/// guardrail; the release frame is the budget). Run with
/// `cargo test -p delu-pad --bin delu-pad frame_cost_of_a_title_travel -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_of_a_title_travel(cx: &mut TestAppContext) {
    let (ws, cx) = two_notes(cx);
    playful(cx);
    let (_, box_) = row_box(&ws, cx, "Beta title travels far");
    click_row(cx, box_);
    draw(cx, &ws, SIZE);
    assert!(travelling(&ws, cx).is_some());
    let mut draws_cpu = Vec::new();
    let mut draws_wall = Vec::new();
    for step in 0..30u64 {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(step * 8)));
        let clocks = super::FrameClocks::start();
        frame(&ws, cx);
        let (cpu, wall) = clocks.elapsed();
        draws_cpu.push(cpu.as_secs_f64() * 1000.);
        draws_wall.push(wall.as_secs_f64() * 1000.);
    }
    unfreeze();
    draws_cpu.sort_by(|a, b| a.total_cmp(b));
    let p95 = draws_cpu[(draws_cpu.len() * 95 / 100).min(draws_cpu.len() - 1)];
    let wall_min = draws_wall.iter().copied().fold(f64::INFINITY, f64::min);
    println!(
        "title travel cpu frames: median {:.2} ms, p95 {p95:.2} ms, max {:.2} ms, wall min {wall_min:.2} ms (budget: p95 6 ms native, 16 ms web)",
        draws_cpu[draws_cpu.len() / 2],
        draws_cpu[draws_cpu.len() - 1]
    );
    // The budget this printout states, asserted (A16-08): one frame in release; in a
    // debug build on a loaded machine the measured p95 was ~80 ms, so ~3x that. Both
    // clocks, per `FrameClocks`: cpu p95 is the honest tail without descheduling,
    // and the wall minimum catches a frame that blocks.
    let budget = if cfg!(debug_assertions) { 250.0 } else { 16.0 };
    assert!(
        p95 <= budget && wall_min <= budget,
        "title travel cpu p95 {p95:.2} ms, wall min {wall_min:.2} ms is over the {budget} ms budget"
    );
}
