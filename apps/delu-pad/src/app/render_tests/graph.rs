//! Graph zoom, navigation, strip, scope and cards.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    GraphNotice, GraphTopBar, SIZES, assert_inside, draw, draw_graph_until_ready,
    draw_until_graph_built, editor_focused, note_place, open, open_files, open_files_with,
    open_library, open_with_a_tension, open_with_note, open_with_text, open_with_two_notes,
    phone_graph_point, plain_frame,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};

/// QA 57 item 5: the zoom buttons move the camera and the readout follows, once the button's move
/// lands (the badge is drawn from the camera the canvas reports, not from the layout).
#[gpui::test]
fn the_graph_zoom_buttons_move_the_camera_and_the_readout(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // a picked note: a press on a zoom button is the button's, not the canvas's (it used to clear
    // the pick and refit, which hid the zoom it had just made)
    let path = ws.read_with(cx, |w, _| {
        w.gx.scene
            .as_ref()
            .and_then(|s| s.nodes.first().map(|n| n.key.as_str().to_owned()))
            .expect("a node")
    });
    ws.update(cx, |w, cx| {
        w.gx.selected = Some(path.clone());
        w.gx.picked = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // Off: the camera lands at once, as a reduced-motion system would
    crate::delu_graph::ui::canvas::force_camera_off(true);
    let zoom = ws.read_with(cx, |w, _| w.gx.cam.get().expect("fitted").zoom);
    let plus = cx.debug_bounds("z-in").expect("the zoom-in button");
    cx.simulate_click(plus.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(path.as_str()),
            "the zoom button's press never reaches the canvas"
        )
    });
    let zoomed = ws.read_with(cx, |w, _| w.gx.cam.get().expect("zoomed").zoom);
    assert!(
        (zoomed / zoom - 1.3).abs() < 0.01,
        "one press of + zooms by 1.3: {zoom} -> {zoomed}"
    );
    let badge = cx
        .debug_bounds("gx-zoom-pct")
        .expect("the zoom readout is drawn");
    assert!(
        badge.size.width > px(10.) && badge.right() < px(1440.),
        "the readout stands in the canvas: {badge:?}"
    );
    let minus = cx.debug_bounds("z-out").expect("the zoom-out button");
    cx.simulate_click(minus.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let back = ws.read_with(cx, |w, _| w.gx.cam.get().expect("zoomed out").zoom);
    assert!(
        (back / zoomed - 1. / 1.3).abs() < 0.01,
        "one press of − undoes it: {zoomed} -> {back}"
    );
    crate::delu_graph::ui::canvas::force_camera_off(false);
}

/// QA 57: the Graph's first-open card wraps its title inside the card, and the filter chips stay in
/// their row at every width the QA frames use (owner's screenshot, native, 6 Dec 2026).
#[gpui::test]
fn graph_text_stays_inside_its_boxes(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..12).map(|i| format!("Note {i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let (ws, cx) = open_library(cx, &refs);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.onboarded = false, cx);
        w.gx_open(Mode::Graph, cx);
    });
    for (w, h) in [
        (1440., 900.),
        (1100., 900.),
        (1000., 900.),
        (820., 1100.),
        (390., 844.),
    ] {
        draw_graph_until_ready(cx, &ws, (w, h));
        let card = cx.debug_bounds("gx-onboarding");
        let title = cx.debug_bounds("gx-onboarding-title");
        if card.is_some() && title.is_some() {
            assert_inside(cx, "gx-onboarding", "gx-onboarding-title");
        }
        let phone = ws.read_with(cx, |_, cx| crate::delu_mobile::env(cx).layout.phone());
        if phone {
            // the phone puts the same chips in its filter sheet
            assert!(cx.debug_bounds("gx-chips-row").is_none());
        } else {
            let row = cx
                .debug_bounds("gx-chips-row")
                .unwrap_or_else(|| panic!("the chips row at {w}"));
            assert!(
                row.origin.x >= px(0.) && row.right() <= px(w) + px(0.5),
                "the chips row runs past the window at {w}: {row:?}"
            );
        }
    }
}

#[gpui::test]
fn graph_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        for m in [Mode::Graph, Mode::Tensions, Mode::Table] {
            ws.update(cx, |w, cx| w.gx_open(m, cx));
            draw(cx, &ws, s);
        }
    }
}

/// Back from a note opened off the Graph returns to it as it was left: the note in focus, the camera.
#[gpui::test]
fn graph_comes_back_with_its_focus_and_camera(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Camera;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let (id, rel) = ws.read_with(cx, |w, _| {
        let e = w.entries.iter().next().expect("a note");
        (e.id.clone(), e.meta.rel.clone())
    });
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.gx.selected = Some(rel.clone());
        w.gx.touched.set(true);
        w.gx.cam.set(Some(Camera {
            x: 10.,
            y: 20.,
            zoom: 0.65,
        }));
        cx.notify();
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Graph);
        assert_eq!(w.gx.selected.as_deref(), Some(rel.as_str()), "the focus");
        let c = w.gx.cam.get().expect("a camera");
        assert!((c.zoom - 0.65).abs() < 1e-3, "zoom {}", c.zoom);
    });
}

/// Enter in the Graph opens the note in focus, not the sidebar's cursor row.
#[gpui::test]
fn enter_in_the_graph_opens_the_focused_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    let (first, second) = ws.read_with(cx, |w, _| {
        let mut it = w.entries.iter().map(|e| (e.id.clone(), e.meta.rel.clone()));
        (it.next().expect("one"), it.next().expect("two"))
    });
    ws.update_in(cx, |w, window, cx| w.open(&first.0, window, cx));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.gx.selected = Some(second.1.clone());
            window.focus(&w.focus.clone(), cx);
        })
    });
    cx.simulate_keystrokes("enter");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current.as_deref(), Some(second.0.as_str()))
    });
}

/// A window that lands on the Graph with no note open (a reload on #/graph) has not given the graph its
/// library yet: the Graph opens it, and fills once the index is built (QA 26, "Nothing to draw yet").
#[gpui::test]
fn the_graph_opened_before_any_note_fills_when_the_index_arrives(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Parking", "Newsletter", "Cities"]
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                format!("# {n}\n\nSee [[Parking]] and [[Cities]] for the quota.\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files_with(cx, &files, false);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let notes = ws.read_with(cx, |w, cx| w.graph.read(cx).status().notes);
    assert_eq!(notes, 3, "the graph read the library");
    // the reader's contradictions (the graph's tensions) do not wait for a note to be opened
    assert!(
        ws.read_with(cx, |w, _| w.reader.bridge.is_some()),
        "the reader's bridge covers the library, so the tensions are the same as through a note"
    );
    let drawn = ws.update(cx, |w, cx| w.gx_scene(cx).map_or(0, |s| s.nodes.len()));
    assert_eq!(drawn, 3, "the Graph has every note to draw");
}

/// Every row of the Table is the list's width, so the rules between them end at one place.
#[gpui::test]
fn the_tables_rows_end_at_one_place(cx: &mut TestAppContext) {
    let files = [
        ("Parking", "# Parking\n\nSee [[Housing]] and [[Transit]].\n"),
        ("Housing", "# Housing\n\nRents follow.\n"),
        ("Transit", "# Transit\n\nBuses follow.\n"),
    ]
    .map(|(a, b)| (a.to_owned(), b.to_owned()));
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Table, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let ends: Vec<f32> = ["gx-table-row-0", "gx-table-row-1"]
        .into_iter()
        .filter_map(|row| cx.debug_bounds(row))
        .map(|b| f32::from(b.origin.x + b.size.width))
        .collect();
    let foot = cx
        .debug_bounds("gx-table-foot")
        .expect("the Table is drawn");
    let edge = f32::from(foot.origin.x + foot.size.width);
    assert!(!ends.is_empty(), "the Table has rows");
    for end in ends {
        assert!((end - edge).abs() < 0.5, "{end} against {edge}");
    }
}

/// Nav audit finding 4: Graph mode chips are positions on the one Graph entry, not
/// places. A chip switch adds no history and keeps the sequence; Back leaves the Graph
/// in one step from any mode, and Esc from a chip-switched mode leaves instead of
/// oscillating between modes.
#[gpui::test]
fn graph_mode_switches_add_no_history(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    let seq = ws.read_with(cx, |w, _| w.nav.seq());
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Table, cx));
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.seq()),
        seq,
        "the Table chip added a history entry"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.here().cloned()),
        Some(Place::Table)
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.nav.peek(Dir::Back, |_| true).cloned()),
        Some(Place::Note(ws.read_with(cx, |w, _| w.store.key(&note)))),
        "Back stops at the Graph mode place"
    );
    // Esc from the Table chip leaves the Graph in one press.
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Doc,
        "Esc stopped at the Graph mode instead of leaving"
    );
}

/// One Back step from Tensions returns to where the person was: the Graph or its table, with
/// the note in focus and the chips as they were left. Both ways in: the view switch, and
/// opening it outright (the palette).
#[gpui::test]
fn back_from_tensions_returns_to_the_graph_as_it_was_left(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::{ALL_ON, Filter};
    use crate::nav_history::Dir;
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    for (left, outright) in [
        (Mode::Graph, false),
        (Mode::Graph, true),
        (Mode::Table, false),
        (Mode::Table, true),
    ] {
        ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
        draw(cx, &ws, (1360., 900.));
        let mask = ALL_ON & !Filter::Similar.bit();
        ws.update(cx, |w, cx| {
            w.gx_set_mode(left, cx);
            w.gx.mask = mask;
            cx.notify();
        });
        draw(cx, &ws, (1360., 900.));
        let focus = ws.read_with(cx, |w, _| w.gx.selected.clone());
        assert!(focus.is_some(), "the open note is in focus");
        ws.update(cx, |w, cx| {
            if outright {
                w.gx_open(Mode::Tensions, cx)
            } else {
                w.gx_set_mode(Mode::Tensions, cx)
            }
        });
        draw(cx, &ws, (1360., 900.));
        ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
        draw(cx, &ws, (1360., 900.));
        ws.read_with(cx, |w, _| {
            let case = format!("{left:?}, outright {outright}");
            assert_eq!(w.view, View::Graph, "{case}");
            assert_eq!(w.gx.mode, left, "{case}");
            assert_eq!(w.gx.selected, focus, "{case}");
            assert_eq!(w.gx.mask, mask, "{case}");
        });
        // and the next step leaves the Graph
        ws.update_in(cx, |w, window, cx| w.go(Dir::Back, window, cx));
        draw(cx, &ws, (1360., 900.));
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
        ws.update(cx, |w, cx| {
            w.gx.mask = ALL_ON;
            cx.notify();
        });
    }
}

/// Back into the Graph again and again keeps the zoom to the digit: the layout is not run again for a
/// library that has not changed, so the camera has nothing to follow (QA 26: 196, 192, 188, 184 %).
#[gpui::test]
fn graph_back_keeps_the_zoom_over_round_trips(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Camera;
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let start = Camera {
        x: 12.,
        y: -7.,
        zoom: 1.96,
    };
    ws.update(cx, |w, cx| {
        w.gx.touched.set(true);
        w.gx.cam.set(Some(start));
        cx.notify();
    });
    for trip in 0..4 {
        ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
        draw(cx, &ws, (1360., 900.));
        ws.update_in(cx, |w, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        });
        draw(cx, &ws, (1360., 900.));
        cx.run_until_parked();
        draw(cx, &ws, (1360., 900.));
        let c = ws.read_with(cx, |w, _| w.gx.cam.get().expect("a camera"));
        assert!(
            (c.zoom - start.zoom).abs() < 1e-4,
            "trip {trip}: zoom {} (was {})",
            c.zoom,
            start.zoom
        );
    }
}

/// A tablet window shrunk to a phone: the Graph that was never panned is fitted to the new size, and a tap on a
/// note selects it and opens its sheet (QA 26, at 390: not fitted, a tap did nothing).
#[gpui::test]
fn the_graph_fits_a_phone_and_a_tap_picks_a_note(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (cam, fit) = ws.update(cx, |w, cx| {
        let s = w.gx_scene(cx).expect("a scene");
        let size = w.gx.size.get();
        (w.gx.cam.get().expect("a camera"), s.fit(size, 72.))
    });
    assert!(
        (cam.zoom - fit.zoom).abs() < 1e-4 && (cam.x - fit.x).abs() < 1e-3,
        "fitted to the phone: {cam:?} against {fit:?}"
    );
    // a tap on a note
    let (at, canvas) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let n = f
            .as_ref()
            .and_then(|f| f.nodes.first())
            .expect("a drawn note");
        let o = w.gx.origin.get();
        (
            [n.p[0] + o[0], n.p[1] + o[1]],
            w.gx.canvas.clone().expect("the canvas"),
        )
    });
    canvas.update(cx, |c, cx| {
        c.pointer_down(at);
        c.pointer_up(gpui::point(px(at[0]), px(at[1])), cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.gx.selected.is_some(), "the tap picked a note");
        assert!(w.gx.picked, "and its sheet is up");
    });
}

/// Item 3 (round 3): on a phone the Table keeps one status line: its own
/// footer. The graph strip under it is gone.
#[gpui::test]
fn the_phone_table_has_one_status_line(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Table, cx));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-table-foot").is_some(),
        "the table's own footer line is drawn"
    );
    assert!(
        cx.debug_bounds("gx-strip").is_none(),
        "no second status line under the phone table"
    );
}

/// A tap on a Graph area (a folded disc, not a note) centres the area. Regression: the canvas
/// reported the tap from inside its own update and the Workspace answered by moving the camera
/// on the canvas entity, which GPUI refuses while that entity is already being updated, so
/// tapping an area panicked (found on Android and on the web).
#[gpui::test]
fn a_tap_on_a_graph_area_centres_it(cx: &mut TestAppContext) {
    let mut files = Vec::new();
    for cluster in ["Alpha", "Beta"] {
        for i in 0..15 {
            let me = format!("{cluster} {i}");
            let link1 = format!("{cluster} {}", (i + 1) % 15);
            let link2 = format!("{cluster} {}", (i + 2) % 15);
            let bridge = if me == "Alpha 0" { " [[Beta 0]]" } else { "" };
            files.push((
                me.clone(),
                format!(
                    "# {me}\n\n{cluster} words about {cluster}. See [[{link1}]] and [[{link2}]].{bridge}\n"
                ),
            ));
        }
    }
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // Off: the camera lands at once, as a reduced-motion system would
    crate::delu_graph::ui::canvas::force_camera_off(true);
    let (at, canvas, centre, zoom) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let disc = f
            .as_ref()
            .and_then(|f| f.nodes.iter().find(|n| n.style.is_fold()))
            .expect("a folded area disc is drawn");
        let id = u32::MAX - disc.ix;
        let ar =
            w.gx.scene
                .as_ref()
                .and_then(|s| s.areas.iter().find(|a| a.id == id))
                .expect("the disc's area");
        let o = w.gx.origin.get();
        let before = w.gx.cam.get().expect("a fitted camera");
        let zoom = (160. / (ar.r * 2.)).max(before.zoom) * 1.3;
        (
            [disc.p[0] + o[0], disc.p[1] + o[1]],
            w.gx.canvas.clone().expect("the canvas"),
            ar.c,
            zoom,
        )
    });
    canvas.update(cx, |c, cx| {
        c.pointer_down(at);
        c.pointer_up(gpui::point(px(at[0]), px(at[1])), cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    crate::delu_graph::ui::canvas::force_camera_off(false);
    ws.read_with(cx, |w, _| {
        let cam = w.gx.cam.get().expect("the camera");
        assert!(
            (cam.x - centre[0]).abs() < 1e-3 && (cam.y - centre[1]).abs() < 1e-3,
            "the tap centred the area: {cam:?} against {centre:?}"
        );
        assert!(
            (cam.zoom - zoom).abs() < 1e-3,
            "zoomed to the area: {cam:?} against {zoom}"
        );
    });
}

/// S6-1 (review round 4): tapping an idea disc selects the idea AND its note, so the
/// inspector (with the idea section) is reachable by tap on mouse and touch alike.
#[gpui::test]
fn a_tap_on_an_idea_disc_selects_its_note_and_the_idea(cx: &mut TestAppContext) {
    let files = vec![
        (
            "Essays/Parking".to_owned(),
            "# Parking\n\nParking mandates are a hidden tax on every renter in the city. See [[Kerb]] for the kerb. Minimum lot sizes make housing cost more in every town.\n".to_owned(),
        ),
        (
            "Essays/Kerb".to_owned(),
            "# Kerb\n\nThe kerb is where the bill lands for everyone who parks there.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Essays/Parking.md", 2.0);
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    let (at, canvas, want_id) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let f = f.as_ref().expect("a frame");
        let scene = w.gx.scene.as_ref().expect("scene");
        let note_ix = scene.by_path["Essays/Parking.md"];
        let disc = f
            .ideas
            .iter()
            .find(|i| i.note == note_ix)
            .expect("an idea disc is drawn past the excerpt zoom");
        let o = w.gx.origin.get();
        (
            [disc.p[0] + o[0], disc.p[1] + o[1]],
            w.gx.canvas.clone().expect("the canvas"),
            disc.id.clone(),
        )
    });
    canvas.update(cx, |c, cx| {
        c.pointer_down(at);
        c.pointer_up(gpui::point(px(at[0]), px(at[1])), cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.selected.as_deref(),
            Some("Essays/Parking.md"),
            "the tap selected the idea's note"
        );
        assert_eq!(w.gx.idea_selected, Some(want_id), "and the idea itself");
    });
}

/// The Graph's strip says what the scope keeps ("scope: Journal · 1 note"), and "Near this note" has a count.
#[gpui::test]
fn the_graph_strip_names_the_scope_and_its_notes(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scope::Scope;
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/Parking".to_owned(), "# Parking\n\nx\n".to_owned()),
            ("Essays/Kerbs".to_owned(), "# Kerbs\n\nx\n".to_owned()),
            ("Journal/Monday".to_owned(), "# Monday\n\nx\n".to_owned()),
        ],
    );
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.gx_scope_line(), None, "all notes say nothing")
    });
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = Scope::Folder("Essays".into());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx_scope_line().as_deref(),
            Some("scope: Essays \u{b7} 2 notes")
        );
        assert!(w.gx_near_count().is_some(), "Near this note has a count");
    });
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = Scope::Folder("Journal".into());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx_scope_line().as_deref(),
            Some("scope: Journal \u{b7} 1 note")
        )
    });
}

/// QA 49 B10: a portrait tablet (820) keeps the scope in the Graph's top bar, as the desktop
/// does; the phone's scope lives in its filter sheet.
#[gpui::test]
fn the_tablet_graph_top_bar_keeps_the_scope(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.gx_open(Mode::Graph, cx);
    });
    draw(cx, &ws, (820., 1100.));
    let b = cx
        .debug_bounds("gx-scope")
        .expect("the scope in the tablet's top bar");
    assert!(f32::from(b.size.width) > 20., "a real button: {b:?}");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-scope").is_some(),
        "the desktop's scope, where it always was"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-scope").is_none(),
        "the phone's scope is in its filter sheet, not the bar"
    );
}

/// QA 48 C17: a scope names exactly the notes it singles out. The drawn canvas is read, not the
/// scene's plan: every note in the folder is named, and a note outside it is not.
#[gpui::test]
fn a_scoped_folder_names_its_notes_and_no_others(cx: &mut TestAppContext) {
    let mut files: Vec<(String, String)> = (1..=6)
        .map(|i| {
            let links: Vec<String> = (1..=6)
                .filter(|j| *j != i)
                .map(|j| format!("[[S{j}]]"))
                .collect();
            (
                format!("Snailbox/S{i}"),
                format!("# S{i}\n\nA note in the folder. {}\n", links.join(" ")),
            )
        })
        .collect();
    files.push((
        "Cities/C1".to_owned(),
        "# C1\n\nA note outside the scope. [[S1]]\n".to_owned(),
    ));
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1440., 900.));
    // The Graph always names its selected note, even outside the scope, so open a note inside the
    // folder first: which entry `open_files` leaves open depends on the library's modified-time
    // order (the test writes C1 last), and a selected C1 would be named with the scope on.
    let inside = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "S1")
            .map(|e| e.id.clone())
            .expect("S1 is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&inside, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = crate::delu_graph::ui::scope::Scope::Folder("Snailbox".to_owned());
        if let Some(canvas) = w.gx.canvas.clone() {
            canvas.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
    // The canvas repaints on the Workspace's next frame; a fixed two draws read the frame from
    // before the scope change on a loaded machine (QA 49: a fixed number of draws is not a
    // wait). Draw until the painted labels are the scope's, bounded.
    let names_scope = |labels: &[String]| {
        (1..=6).all(|i| labels.iter().any(|l| l == &format!("S{i}")))
            && !labels.iter().any(|l| l == "C1")
    };
    let mut labels = Vec::new();
    for _ in 0..200 {
        draw(cx, &ws, (1440., 900.));
        // `draw` only marks the window dirty; a frame that really renders is what the canvas
        // reads its scope in. `window.refresh()` disables the cached region for this draw, so
        // the labels read below come from after the scope change, not the frame before it.
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        labels = ws.read_with(cx, |w, cx| {
            w.gx.canvas
                .as_ref()
                .map(|c| c.read(cx).painted_labels())
                .unwrap_or_default()
        });
        if names_scope(&labels) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for i in 1..=6 {
        assert!(
            labels.iter().any(|l| l == &format!("S{i}")),
            "S{i} is drawn: {labels:?}"
        );
    }
    assert!(
        !labels.iter().any(|l| l == "C1"),
        "a note outside the scope is not named: {labels:?}"
    );
}

/// QA 51 F3: the loose-notes list follows the Graph's scope, as the canvas does: a narrowed
/// Graph names only the loose notes it keeps.
#[gpui::test]
fn the_loose_list_follows_the_graph_scope(cx: &mut TestAppContext) {
    let files = [
        ("Essays/A".to_owned(), "# A\n\n[[B]]\n".to_owned()),
        ("Essays/B".to_owned(), "# B\n\nSee [[A]].\n".to_owned()),
        (
            "Essays/Loose in".to_owned(),
            "# Loose in\n\nAlone.\n".to_owned(),
        ),
        (
            "Inbox/Loose out".to_owned(),
            "# Loose out\n\nAlone.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    let rows = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let scene = w.gx.scene.clone().expect("the scene");
            let mut p: Vec<String> = w
                .gx_loose_rows(&scene)
                .iter()
                .map(|r| r.path.clone())
                .collect();
            p.sort();
            p
        })
    };
    assert_eq!(
        rows(&ws, cx),
        ["Essays/Loose in.md", "Inbox/Loose out.md"],
        "no scope names every loose note"
    );
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = crate::delu_graph::ui::scope::Scope::Folder("Essays".to_owned());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        rows(&ws, cx),
        ["Essays/Loose in.md"],
        "the scope narrows the loose list too"
    );
}

/// QA 58 item 2: on Android the Graph's footer ran under the gesture bar. A phone's or tablet's
/// bottom bar adds the system's bottom inset below its line, as the note's status bar does
/// (design-notes 11.10): with a 24 px home indicator the strip is 52 px tall and its words end
/// above the 820 mark, and with no inset it is the same 28 px bar the desktop draws.
#[gpui::test]
fn the_graph_footer_clears_the_phone_gesture_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        top: 24.,
        right: 0.,
        bottom: 24.,
        left: 0.,
    });
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    let strip = cx.debug_bounds("gx-strip").expect("the strip is drawn");
    let text = cx
        .debug_bounds("gx-strip-text")
        .expect("the strip's words are drawn");
    assert!(
        f32::from(strip.size.height) >= 52. - 0.5,
        "the strip takes the inset below its 28 px line: {strip:?}"
    );
    assert!(
        (f32::from(strip.bottom()) - 844.).abs() <= 0.5,
        "the strip's bar runs to the window's bottom edge: {strip:?}"
    );
    assert!(
        f32::from(text.bottom()) <= 844. - 24. + 0.5,
        "the footer's words sit above the gesture bar: {text:?}"
    );
    // No inset (a desktop, or a device without a gesture bar): the design's 28 px strip.
    crate::delu_mobile::clear_safe();
    draw(cx, &ws, (390., 844.));
    let strip = cx.debug_bounds("gx-strip").expect("the strip is drawn");
    assert!(
        (f32::from(strip.size.height) - 28.).abs() <= 0.5,
        "without an inset the strip is 28 px: {strip:?}"
    );
}

/// The owner's phone bug (APK 0.1.0+cf9daf7): one finger dragged across the Graph did nothing. Android sends the
/// drag as raw touches, GPUI's recognizer turns them into scroll steps (`ScrollSource::Touch`), and the canvas used
/// every scroll step as a zoom, so a horizontal drag was a zoom by 1. This is the phone route end to end: 390 wide,
/// touch chrome, a diagonal finger pans the camera on both axes at once (idea-visualisation §7.2; the canvas opts
/// out of the recognizer's axis lock) and the zoom stays put.
#[gpui::test]
fn a_one_finger_drag_pans_the_phone_graph(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (at, origin, width) = phone_graph_point(cx, &ws, false);
    assert!(
        at.x > origin.x && at.x < origin.x + px(width),
        "the drag starts inside the canvas: {at:?}"
    );
    crate::delu_graph::ui::canvas::force_camera_off(true);
    let before = ws.read_with(cx, |w, _| w.gx.cam.get().expect("fitted"));
    let touch = |phase, x: f32, y: f32| gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: gpui::point(px(x), px(y)),
        predicted_position: None,
        force: None,
    };
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    cx.simulate_event(touch(gpui::TouchPhase::Started, x, y));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, x + 60., y + 40.));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, x + 120., y + 80.));
    draw(cx, &ws, (390., 844.));
    let after = ws.read_with(cx, |w, _| w.gx.cam.get().expect("panned"));
    assert!(
        (after.x - (before.x - 120. / before.zoom)).abs() < 0.01
            && (after.y - (before.y - 80. / before.zoom)).abs() < 0.01,
        "120 x 80 px of finger pan the camera: {before:?} -> {after:?}"
    );
    assert_eq!(after.zoom, before.zoom, "a one-finger drag is not a zoom");
    cx.simulate_event(touch(gpui::TouchPhase::Ended, x + 120., y + 80.));
    draw(cx, &ws, (390., 844.));
    crate::delu_graph::ui::canvas::force_camera_off(false);
}

/// A tap on a note in the phone's Graph still selects it and raises the peek sheet: the touch recognizer
/// synthesizes the press and the release, and the canvas's click route is the same as a mouse's
/// (idea-visualisation §7.2, "Tap | node | Select, raise the peek sheet").
#[gpui::test]
fn a_touch_tap_on_a_phone_graph_note_selects_it(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (at, _, _) = phone_graph_point(cx, &ws, true);
    let key = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let ix = f
            .as_ref()
            .and_then(|f| f.nodes.iter().find(|n| !n.style.is_fold()))
            .map(|n| n.ix)
            .expect("a painted note");
        w.gx.scene
            .as_ref()
            .map(|s| s.nodes[ix as usize].key.as_str().to_owned())
            .expect("the scene")
    });
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(2),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(key.as_str()),
            "the tap selected the note"
        );
        assert!(w.gx.picked, "the tap raised the note's sheet");
    });
}

/// The page scrollbar: at rest its thumb is not drawn; dragged half way down the track, the page
/// stands half way through it. Phase 1's check that the page element still feeds the same thumb
/// and lands a drag where it did.
#[gpui::test]
fn dragging_the_page_thumb_lands_the_page_where_the_thumb_goes(cx: &mut TestAppContext) {
    use crate::design::scroll::{PAD, THUMB, WINDOW_R, ends_for};
    let text: String = (0..40)
        .map(|i| {
            format!(
                "Paragraph {i}: cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n"
            )
        })
        .collect();
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1000., 700.));
    draw(cx, &ws, (1000., 700.));
    let (view, content) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, content, _) = e.page.estimated_scroll_metrics();
        (e.page.viewport_bounds(), content)
    });
    assert!(content > view.size.height, "the note scrolls: {content:?}");
    // At rest the bar draws nothing: the thumb fades in on hover.
    let quads = cx.update(|window, _| window.painted_quads());
    let right = f32::from(view.right());
    let lane = (right - PAD - THUMB - 1., right - PAD + 1.);
    assert!(
        !quads.iter().any(|q| {
            let (x, w) = (q.bounds.origin.x.as_f32(), q.bounds.size.width.as_f32());
            let h = q.bounds.size.height.as_f32();
            x >= lane.0 && x + w <= lane.1 && w <= THUMB + 1. && h >= 32.
        }),
        "a thumb drawn at rest in {lane:?}"
    );
    // Press the thumb at its top (f = 0), then drag to half the track's travel.
    let x = view.right() - px(PAD + THUMB / 2.);
    let top = view.top() + px(PAD);
    let track = view.size.height - px(2. * ends_for(WINDOW_R));
    let thumb = (view.size.height * (view.size.height / content))
        .max(px(32.))
        .min(track);
    let press = point(x, top + px(1.));
    cx.simulate_mouse_move(press, None, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 700.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let travel = (track - thumb).max(px(1.));
    let to = point(x, press.y + travel * 0.5);
    cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1000., 700.));
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    for _ in 0..10 {
        draw(cx, &ws, (1000., 700.));
    }
    let (offset, content, view_h) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .estimated_scroll_metrics()
    });
    let f = f32::from(offset) / f32::from(content - view_h);
    assert!(
        (f - 0.5).abs() < 0.12,
        "the drag stopped at {f} ({offset:?} of {content:?} less {view_h:?})"
    );
}

/// The Graph's strip carries the list's last line: with similar notes on and no AI, Set up
/// opens the Delu AI page, not Vault and files.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_graph_strips_set_up_opens_the_delu_ai_page(cx: &mut TestAppContext) {
    let _device = super::last_line::device(true, true);
    let (ws, cx) = open_with_two_notes(cx);
    // The strip speaks once it is known whether the files are here.
    ws.update(cx, |w, cx| w.similar_check(cx));
    cx.run_until_parked();
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphNotice(for_view));
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.run_until_parked();
    let button = cx
        .debug_bounds("gx-notice-btn")
        .expect("the strip says the list's last line");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.settings_page,
            Page::Reader,
            "Set up leads to the providers"
        );
    });
}

/// The layout switch holds only layouts that work: Links, and Table right beside it. A dead
/// "Meaning" segment stood between them.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_graph_layout_switch_is_links_and_table(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphTopBar(for_view));
    cx.simulate_resize(size(px(1360.), px(700.)));
    cx.run_until_parked();
    let links = cx.debug_bounds("lay-links").expect("Links");
    let table = cx.debug_bounds("lay-table").expect("Table");
    assert_eq!(
        f32::from(table.left() - links.right()),
        2.,
        "nothing stands between Links and Table"
    );
}

/// At 1024 wide and on a tablet on end the narrow bar keeps both halves of the view switch,
/// so it says which view is on, and Find is a button that opens the field.
#[gpui::test]
fn the_narrow_graph_bar_keeps_the_switch_and_find(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h, touch) in [
        (1024., 768., false),
        (768., 1000., true),
        (620., 900., true),
    ] {
        cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, touch));
        ws.update(cx, |w, cx| {
            w.sidebar_open = true;
            w.gx_open(Mode::Graph, cx);
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let at = format!("{w}x{h}");
        for id in ["lay-links", "lay-table", "gx-find-btn", "graph-close"] {
            let b = cx.debug_bounds(id);
            let b = b.unwrap_or_else(|| panic!("{id} is drawn, {at}"));
            assert!(
                b.left() >= px(0.) && b.right() <= px(w),
                "{id} {b:?} is on screen, {at}"
            );
        }
        let button = cx.debug_bounds("gx-find-btn").expect("Find");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let field = cx.debug_bounds("gx-find").expect("the field opens");
        assert!(field.size.width > px(100.), "room to type, {at}: {field:?}");
        assert!(
            cx.update(|window, cx| ws.read(cx).gx_find_focused(window, cx)),
            "with the caret in it, {at}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("gx-find-btn").is_some(),
            "Esc closes it, {at}"
        );
        assert!(cx.debug_bounds("lay-table").is_some(), "{at}");
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A window too narrow for the whole bar shows Table as its icon and keeps Tensions in the
/// three-dot menu, on by pointer or keyboard, with the dots filled while it is on. Nothing is
/// squeezed: Find keeps its size and the scope its room.
#[gpui::test]
fn a_narrow_graph_bar_keeps_tensions_in_the_menu(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.gx_open(Mode::Graph, cx);
        w.gx_force_counts(99);
    });
    let mode = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.gx.mode);
    for (touch, find) in [(false, 28.), (true, 44.)] {
        cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, touch));
        let narrow = (660., 900.);
        let draws = |cx: &mut VisualTestContext, size| {
            draw(cx, &ws, size);
            draw(cx, &ws, size);
        };
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let b = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
            cx.simulate_click(b.center(), gpui::Modifiers::none());
            draws(cx, narrow);
        };
        let width = |cx: &mut VisualTestContext, id: &'static str| {
            f32::from(cx.debug_bounds(id).expect(id).size.width)
        };
        draws(cx, (1600., 900.));
        let scope = width(cx, "gx-scope");
        draws(cx, narrow);
        assert!(cx.debug_bounds("gx-pill-tb-tens").is_none(), "no room");
        assert_eq!(width(cx, "gx-find-btn"), find, "Find is not squeezed");
        assert!(width(cx, "lay-table") < 40., "Table is its icon");
        assert_eq!(width(cx, "gx-scope"), scope, "the scope keeps its name");
        let close = cx.debug_bounds("graph-close").expect("Close");
        assert!(close.right() <= px(narrow.0), "{close:?}");
        assert!(cx.debug_bounds("gx-more-on").is_none(), "nothing is on");

        click(cx, "gx-more");
        click(cx, "gx-more-tens");
        assert_eq!(mode(cx), Mode::Tensions);
        assert!(cx.debug_bounds("gx-more-tens").is_none(), "the menu shuts");
        assert!(cx.debug_bounds("gx-more-on").is_some(), "the dots say so");
        click(cx, "gx-more");
        click(cx, "gx-more-tens");
        assert_eq!(mode(cx), Mode::Graph);
        assert!(cx.debug_bounds("gx-more-on").is_none());

        // the keyboard: the three dots, then the first row
        let more = cx.debug_bounds("gx-more").expect("the dots");
        let reached = (0..200).any(|_| {
            cx.simulate_keystrokes("tab");
            draw(cx, &ws, narrow);
            cx.debug_bounds("focus-ring")
                .is_some_and(|ring| ring.center() == more.center())
        });
        assert!(reached, "Tab reaches the dots");
        for key in ["enter", "enter"] {
            cx.simulate_keystrokes(key);
            let keystroke = gpui::Keystroke::parse(key).expect("parses");
            cx.update(|window, cx| {
                use gpui::InputEvent as _;
                window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
            });
            cx.run_until_parked();
            draws(cx, narrow);
        }
        assert_eq!(mode(cx), Mode::Tensions, "Enter, Enter");
        ws.update(cx, |w, cx| w.gx_set_mode(Mode::Graph, cx));

        // with room again the button is back on the bar, and the menu has no row for it
        draws(cx, (1600., 900.));
        assert!(cx.debug_bounds("gx-pill-tb-tens").is_some());
        assert!(width(cx, "lay-table") > 40., "and Table its word");
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Slice 11 (E1), as amended by slices A and B: Linked here stands inside the panel's
/// Links group — a quoted line previews in place; only its Open button opens the
/// linking note at its block, with the quoted words selected.
/// A link between notes in two main folders: the Graph of the one in front has the other note as
/// a dot with its line, lists it once, offers nothing that would write about it, and opens it.
#[gpui::test]
fn a_link_into_another_main_folder_has_its_dot_and_line(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    let base = delu_doc::test_dir::test_dir("delu-graph-across");
    let files = [
        ("One/Here.md", "See [out](../Two/There.md) and [[Third]].\n"),
        ("One/Third.md", "Alone.\n"),
        ("Two/There.md", "Back to [here](../One/Here.md).\n"),
        ("Two/Apart.md", "No link to the first folder.\n"),
    ];
    for (rel, text) in files {
        let path = base.join(rel);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("temp library");
        std::fs::write(path, text).expect("note");
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let folders = delu_doc::top_folders::TopFolders::transient();
        let store = crate::shared_store::SharedStore::with_top_folders(folders);
        store.add_folder(&base.join("One")).expect("first");
        store.add_folder(&base.join("Two")).expect("second");
        cx.set_global(store);
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let here = ws.read_with(cx, |w, _| {
        let e = w.entries.iter().find(|e| e.meta.rel == "Here.md");
        e.expect("listed").id.clone()
    });
    ws.update_in(cx, |w, window, cx| w.open(&here, window, cx));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    let there = ".outside/Two/There.md";
    ws.read_with(cx, |w, cx| {
        let scene = w.gx.scene.as_ref().expect("drawn");
        let mut notes: Vec<&str> = scene.by_path.keys().map(String::as_str).collect();
        notes.sort_unstable();
        assert_eq!(notes, [there, "Here.md", "Third.md"]);
        let links = w.gx_link_entries("Here.md", cx);
        let to: Vec<_> = links.iter().filter(|l| l.rel == there).collect();
        assert!(
            matches!(to.as_slice(), [l] if l.incoming && l.outgoing),
            "one entry, both ways"
        );
        let card = w.gx_card_with("Here.md", there, cx).expect("a card");
        assert!(
            card.picks().rows().is_empty(),
            "nothing to write into a note"
        );
    });
    // on screen it has its title and its folder, never the path the Graph knows it by
    ws.read_with(cx, |w, _| {
        assert_eq!(w.gx_face(there), ("There".to_owned(), None));
        assert_eq!(
            crate::delu_graph::outside::outside_place(there).as_deref(),
            Some("Two")
        );
        assert!(
            w.gx_face("Here.md").1.is_some_and(|words| words > 0),
            "a note here is counted"
        );
    });
    ws.update(cx, |w, cx| w.gx_select(Some(there.to_owned()), cx));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gx-side-title").is_some(), "the panel");
    assert!(cx.debug_bounds("gx-side-place").is_some(), "its folder");
    ws.update_in(cx, |w, window, cx| w.gx_open_note(there, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        let open = w.current.as_ref().expect("a note is open");
        let e = w.entries.iter().find(|e| &e.id == open).expect("listed");
        assert_eq!((e.meta.rel.as_str(), w.view), ("There.md", View::Doc));
    });
}

#[gpui::test]
fn linked_here_in_the_panel_opens_the_linking_note_at_its_block(cx: &mut TestAppContext) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nQuotas everywhere.\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nFirst para.\n\nSecond para links [[Parking]] here.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    // The startup listing is unparsed until loading ends; end it and re-list parsed, so the
    // listing's wiki scan names Newsletter as linking to Parking (the production path).
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the linked-to note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-group-links").is_some(),
        "the Links group stands in the panel"
    );
    let line = cx
        .debug_bounds("gx-link-entry-0")
        .expect("the linking note's quoted line");
    let newsletter = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Newsletter")
            .map(|e| e.id.clone())
            .expect("the linking note")
    });
    cx.simulate_click(line.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(parking.clone()),
        "a tap on a linked card previews, it never navigates"
    );
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the linking passage previews in place"
    );
    let open = cx
        .debug_bounds("gx-preview-open")
        .expect("the preview's Open button");
    cx.simulate_click(open.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.current.as_deref(),
            Some(newsletter.as_str()),
            "Open opened the linking note"
        );
        assert_eq!(w.view, View::Doc, "still on the note");
        // seeded ordinal 2 (the linking para, third block); editor units run one ahead of
        // block ordinals, so the selection stands in unit 3, covering the quoted line
        let (place, _) = note_place(w, cx);
        assert_eq!(place.anchor.0, 3, "at the linking block: {place:?}");
        assert_eq!(
            place.head.0, 3,
            "the whole quote stands in that block: {place:?}"
        );
        assert!(
            place.head.1 > place.anchor.1,
            "Open highlighted the quoted words: {place:?}"
        );
    });
}

/// Slice 11 (E1), as amended by Connections slice B: the panel's filter chips keep one
/// group on screen, and at 1440 the panel is the 380 px default column at the window's
/// right edge with the note's measure intact beside it — the margin's place, never a
/// sheet over the text. There is no Graph tab and no mini-graph compass.
#[gpui::test]
fn the_connections_panel_chips_filter_and_stand_beside_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let panel = cx.debug_bounds("gx-panel").expect("the panel column");
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "a column at 1440, not the sheet"
    );
    assert!(
        (f32::from(panel.right()) - 1440.).abs() <= 1.
            && (f32::from(panel.size.width) - 380.).abs() <= 1.,
        "the 380 column at the window's right edge: {panel:?}"
    );
    let text = cx
        .debug_bounds("page-text")
        .expect("the note still stands beside the panel");
    assert!(
        text.right() < panel.origin.x - px(40.),
        "the measure keeps its gutter: text {text:?}, panel {panel:?}"
    );
    assert!(
        cx.debug_bounds("cx-seg-Graph").is_none(),
        "no Graph tab on the panel"
    );
    assert!(
        cx.debug_bounds("gx-compass-node-0").is_none(),
        "no mini-graph compass in the panel"
    );
    let chips_found = [
        "cx-filter-All",
        "cx-filter-Tensions",
        "cx-filter-Similar",
        "cx-filter-Links",
    ]
    .iter()
    .map(|c| (c.to_owned(), cx.debug_bounds(c).is_some()))
    .collect::<Vec<_>>();
    assert!(
        cx.debug_bounds("cx-filter-All").is_some(),
        "the All chip first (chips: {chips_found:?})"
    );
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "the Tensions group stands in the one list"
    );
    let chip = cx
        .debug_bounds("cx-filter-Tensions")
        .expect("the Tensions chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.mask),
        crate::delu_graph::ui::PanelFilter::Tensions.mask()
    );
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "only the Tensions group under its chip"
    );
    assert!(
        cx.debug_bounds("gx-group-links").is_none(),
        "the Links group filtered out"
    );
    let chip = cx.debug_bounds("cx-filter-All").expect("the All chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.mask),
        crate::delu_graph::ui::PanelFilter::All.mask()
    );
    assert!(
        cx.debug_bounds("gx-tension-row-0").is_some(),
        "All shows the linked note's one card, under Tensions"
    );
}

/// Slice 11 (E1): the Connections toggle has one destination — with a note open it toggles the per-note panel
/// from the note and from a list view alike, never the full Graph.
#[gpui::test]
fn toggle_connections_toggles_the_panel_from_any_view(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "on, from the note"
    );
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "off again, from the note"
    );
    ws.update(cx, |w, cx| {
        w.show_view(View::Quick(crate::delu_shell::Quick::Pinned), cx)
    });
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "on, from the Pinned page (the note is still open underneath)"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Quick(crate::delu_shell::Quick::Pinned),
        "the Pinned page did not become the Graph"
    );
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "off, from the Pinned page"
    );
}

/// Slice 11 (E1): with no note open, the Connections toggle opens the Graph — the panel has nothing to show.
#[gpui::test]
fn toggle_connections_without_a_note_opens_the_graph(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Graph,
        "no note open: the Graph"
    );
}

/// Slice 11 (E1), as amended by Connections slice B: on the phone the panel is the
/// sheet over the note's foot, and its filter chips — Tensions included — are
/// reachable there. There is no Graph tab on the sheet.
#[gpui::test]
fn the_phone_connections_sheet_carries_the_tensions_filter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    assert!(
        cx.debug_bounds("cx-seg-Graph").is_none(),
        "no Graph tab on the phone sheet"
    );
    assert!(
        cx.debug_bounds("gx-tension-row-0").is_some(),
        "the seeded tension stands in the sheet list"
    );
    let seg = cx
        .debug_bounds("cx-filter-Tensions")
        .expect("the Tensions chip in the sheet");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "only this note's tensions in the sheet"
    );
    assert!(
        cx.debug_bounds("gx-group-links").is_none(),
        "the Links group filtered out in the sheet"
    );
    let seg = cx
        .debug_bounds("cx-filter-All")
        .expect("the All chip in the sheet");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-tension-row-0").is_some(),
        "All shows the linked note's one card, under Tensions"
    );
}

// ---- Connections slice D: live similarity (trigger, consent, signal, Not related) ----

/// Slice D: the live query runs on a pause, never per keystroke and never at idle.
/// unchanged-hash evaluates and not-yet-due evaluates run nothing; the due evaluate
/// runs exactly one; pref off and unfocused run nothing ever.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn debounce_does_no_work_at_idle(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.live_wake.is_none()),
        "idle: no wake before an edit"
    );
    // The test window reports inactive on attach; the run's focus gate reads this.
    ws.update(cx, |w, _cx| w.reader.window_active = true);
    // The index must exist for a query to run (and count): seed the stand-in
    // embedder the graph tests use and let its build land.
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(64))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
    });
    for _ in 0..1000 {
        draw(cx, &ws, (1440., 900.));
        if ws.read_with(cx, |w, cx| w.graph.read(cx).similar_ready()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        ws.read_with(cx, |w, cx| w.graph.read(cx).similar_ready()),
        "the similarity index is built"
    );
    let note = ws.read_with(cx, |w, _| w.reader.path.clone().expect("a note is open"));
    let text = "Minimum lot sizes make housing cost more for everyone here.";
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(10_000, 1_500, &note, 0, text, cx)
    });
    assert!(armed, "pref on: the paragraph arms the pause timer");
    for now in [10_000_u64, 11_000] {
        ws.update(cx, |w, cx| w.gx_live_evaluate(now, cx));
        assert_eq!(
            ws.read_with(cx, |w, _| w.gx.live_queries_run),
            0,
            "not due at {now} ms"
        );
    }
    ws.update(cx, |w, cx| w.gx_live_evaluate(11_500, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "due: exactly one query"
    );
    assert!(
        ws.read_with(cx, |w, _| w.gx.live_wake.is_none()),
        "the one-shot wake is dropped after it fires"
    );
    ws.update(cx, |w, cx| w.gx_live_evaluate(13_000, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "unchanged hash: still one"
    );
    // Never twice for the same context text (owner, CPU first): re-arming the
    // words that just ran arms nothing, and no later evaluate queries them again.
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(14_000, 1_500, &note, 0, text, cx)
    });
    assert!(!armed, "same context text as the last run: no second query");
    ws.update(cx, |w, cx| w.gx_live_evaluate(20_000, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "the last-queried hash gates every later arm"
    );
    // Typing resumes: the pending query is dropped and its wake cancelled, so the
    // due evaluate runs nothing for the stale text.
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(
            21_000,
            1_500,
            &note,
            0,
            "A fresh paragraph typed after the pause ended.",
            cx,
        )
    });
    assert!(armed, "new words arm a new pause");
    ws.update_in(cx, |w, window, cx| w.reader_changed(window, cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.live_wake.is_none()),
        "typing resumed: the wake is cancelled"
    );
    ws.update(cx, |w, cx| w.gx_live_evaluate(22_500, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "the dropped pending query never runs"
    );
    crate::delu_sync::prefs::set_meaning_for_test(Some(false));
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(
            20_000,
            1_500,
            &note,
            0,
            "Another paragraph with at least five whole words.",
            cx,
        )
    });
    assert!(!armed, "pref off: the arm does nothing");
    ws.update(cx, |w, cx| w.gx_live_evaluate(30_000, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "pref off: no query at any time"
    );
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    // Background: an edit while the window is not focused schedules no wake and
    // runs no query at any time. The gates hold at arm time, not only at run time.
    ws.update(cx, |w, cx| {
        w.reader.window_active = false;
        cx.notify();
    });
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(
            40_000,
            1_500,
            &note,
            0,
            "Yet another paragraph with plenty of words in it.",
            cx,
        )
    });
    assert!(!armed, "unfocused: nothing is armed");
    assert!(
        ws.read_with(cx, |w, _| w.gx.live_wake.is_none()),
        "unfocused: no wake scheduled"
    );
    ws.update(cx, |w, cx| w.gx_live_evaluate(41_500, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "unfocused: no query"
    );
    ws.update(cx, |w, cx| {
        w.reader.window_active = true;
        cx.notify();
    });
    for (label, power) in [
        ("on battery", Some((Some(true), None))),
        ("low power", Some((None, Some(true)))),
    ] {
        crate::delu_reader::env::set_power_for_test(power);
        let text = format!("The {label} gate needs five whole words to hold.");
        let armed = ws.update(cx, |w, cx| {
            w.gx_live_arm_text(50_000, 1_500, &note, 0, &text, cx)
        });
        assert!(!armed, "{label}: nothing is armed");
        assert!(
            ws.read_with(cx, |w, _| w.gx.live_wake.is_none()),
            "{label}: no wake scheduled"
        );
        ws.update(cx, |w, cx| w.gx_live_evaluate(51_500, cx));
        assert_eq!(
            ws.read_with(cx, |w, _| w.gx.live_queries_run),
            1,
            "{label}: no query"
        );
    }
    crate::delu_reader::env::set_power_for_test(None);
    // No word minimum (owner, 15 Dec 2026, as for reads): a three-word paragraph
    // queries like any other — before this it was dropped at the gate, so Similar
    // while you write said nothing close while Similar passages found the note.
    let armed = ws.update(cx, |w, cx| {
        w.gx_live_arm_text(60_000, 1_500, &note, 0, "Short bus rides.", cx)
    });
    assert!(armed, "a short paragraph arms");
    ws.update(cx, |w, cx| w.gx_live_evaluate(61_500, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        2,
        "a short paragraph runs its query"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Slice D: group states (indexing, hits, dot at both widths) and switch-off cleanup.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn live_group_states(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    // Notes in a folder: the crumb is short, so the top bar has room for Links.
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Essays/Parking".to_owned(),
                "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
            ),
            (
                "Essays/Newsletter".to_owned(),
                "# Newsletter\n\nCities copy the same parking quota.\n".to_owned(),
            ),
        ],
    );
    draw(cx, &ws, (1440., 900.));
    // `open_files`' first open can land back on the folder page after a draw (which
    // entry it leaves open depends on modified-time order), and the panel renders
    // only in Doc view: open Parking explicitly, as the scope tests above do.
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays/Parking.md")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    // Model ready, nothing close yet: no group, and no block says so.
    ws.update(cx, |w, _cx| {
        w.sync.embed = crate::delu_sync::EmbedPhase::Ready;
    });
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gx-live-group").is_none());
    let (note, other) = ws.read_with(cx, |w, _| {
        let note = w.reader.path.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .find(|e| e.meta.rel != note)
            .map(|e| e.meta.rel.clone())
            .expect("a second note");
        (note, other)
    });
    let query = "Cities copy the same parking quota everywhere.";
    ws.update(cx, |w, cx| {
        w.gx.live_for = Some(LiveQuery {
            note_rel: note.clone(),
            block: 0,
            hash: delu_graph::content_hash(query),
            text: query.to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![LiveHit {
            key: delu_graph::NoteKey::new(&other).expect("a note key"),
            block: 1,
            bytes: 0..10,
            score: 0.9,
            quote: "Cities copy the same parking quota.".to_owned(),
            hit_text: "Cities copy the same parking quota.".to_owned(),
            query_note: delu_graph::NoteKey::new(&note).expect("a note key"),
            query_hash: delu_graph::content_hash(query),
            cut: false,
        }];
        cx.notify();
        w.sync.embed = crate::delu_sync::EmbedPhase::Ready;
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "hit row at 1440"
    );
    // The live block stays inside the panel at desktop width.
    assert_inside(cx, "gx-panel", "gx-live-group");
    assert!(
        cx.debug_bounds("tb-conn-live-dot").is_some(),
        "desktop Links dot"
    );
    assert!(
        cx.debug_bounds("gx-live-subline").is_none(),
        "no header subline repeats the list (gallery redesign)"
    );
    assert!(
        cx.debug_bounds("gx-group-near").is_some(),
        "the Near this paragraph heading stands over its hits"
    );
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("gx-live-hit-0").is_some(), "hit row at 390");
    assert!(
        cx.debug_bounds("phone-conn-live-dot").is_some(),
        "phone Links dot"
    );
    assert_inside(cx, "gx-panel-sheet", "gx-live-hit-0");
    let ran_before = ws.read_with(cx, |w, _| w.gx.live_queries_run);
    ws.update(cx, |w, cx| {
        w.reader.window_active = true;
        cx.notify();
    });
    let armed_wake = ws.update(cx, |w, cx| {
        let now = crate::delu_reader::clock::now_ms();
        assert!(
            // Fresh words: the planted `live_for` above already carries `query`'s
            // hash, and the hash gate rightly refuses to arm the same text twice.
            w.gx_live_arm_text(
                now,
                1_500,
                &note,
                0,
                "Cities copy the same parking quota everywhere, again.",
                cx
            ),
            "pref on: armed"
        );
        w.gx.live_wake.is_some()
    });
    assert!(armed_wake, "a wake is pending before switch-off");
    ws.update(cx, |w, cx| w.sync_set_meaning_search(false, cx));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.live_hits.is_empty(), "switch-off clears hits");
        assert!(w.gx.live_for.is_none(), "switch-off clears the armed query");
        assert!(w.gx.live_wake.is_none(), "switch-off cancels the wake");
        assert_eq!(w.gx.live_queries_run, ran_before, "counter frozen");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("tb-conn-live-dot").is_none(),
        "no dot after switch-off"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Slice D: "Not related" on a live hit removes it in the panel at once (the sticky
/// log entry and lapse rules are the core test beside `dismiss_passage`).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn live_not_related_removes_the_hit(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1440., 900.));
    let (note, other) = ws.read_with(cx, |w, _| {
        let note = w.reader.path.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .find(|e| e.meta.rel != note)
            .map(|e| e.meta.rel.clone())
            .expect("a second note");
        (note, other)
    });
    let query = "Cities copy the same parking quota everywhere.";
    let hit_text = "Cities copy the same parking quota.";
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.gx.live_for = Some(LiveQuery {
            note_rel: note.clone(),
            block: 0,
            hash: delu_graph::content_hash(query),
            text: query.to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![LiveHit {
            key: delu_graph::NoteKey::new(&other).expect("a note key"),
            block: 1,
            bytes: 0..10,
            score: 0.9,
            quote: hit_text.to_owned(),
            hit_text: hit_text.to_owned(),
            query_note: delu_graph::NoteKey::new(&note).expect("a note key"),
            query_hash: delu_graph::content_hash(query),
            cut: false,
        }];
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let no_sel = format!("gx-live-no-{other}-1");
    assert!(
        bounds_of(cx, &no_sel).is_none(),
        "actions stay hidden until the card is picked"
    );
    let card = cx.debug_bounds("gx-live-hit-0").expect("the hit card");
    cx.simulate_click(card.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let no = bounds_of(cx, &no_sel).expect("Not related button");
    cx.simulate_click(no.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.live_hits.is_empty(), "hit removed at once")
    });
    assert!(
        cx.debug_bounds("tb-conn-live-dot").is_none(),
        "dot goes with last hit"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Owner, 11 Dec 2026: while the model downloads, verifies or loads, the sheet
/// says so (with the percent while downloading); when the hits land while the
/// sheet is open they appear in place, no close-and-reopen needed.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_download_is_counted_once_and_hits_arrive_in_place(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::EmbedPhase;
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.sync.embed = EmbedPhase::Downloading;
        w.sync.embed_received = 15_000_000;
        w.sync.embed_total = Some(30_000_000);
        w.sync.embed_verifying = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    // Progress is said once: the footer counts it and no block above repeats it.
    let line = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.download_line().map(|(line, _)| line))
    };
    assert_eq!(line(cx).as_deref(), Some("Downloading 15 of 30 MB"));
    assert!(cx.debug_bounds("gx-foot-text").is_some());
    ws.update(cx, |w, cx| {
        w.sync.embed_verifying = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        line(cx).as_deref(),
        Some("Checking the files on this device\u{2026}"),
        "the check after the bytes is verifying"
    );
    ws.update(cx, |w, cx| {
        w.sync.embed = EmbedPhase::Loading;
        w.sync.embed_verifying = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-group").is_none(),
        "loading has no block in the list; the foot says it"
    );
    // The arrival itself, sheet still open: hits land and paint in place.
    let (note, other) = ws.read_with(cx, |w, _| {
        let note = w.reader.path.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .find(|e| e.meta.rel != note)
            .map(|e| e.meta.rel.clone())
            .expect("a second note");
        (note, other)
    });
    let query = "Cities copy the same parking quota everywhere.";
    ws.update(cx, |w, cx| {
        w.sync.embed = EmbedPhase::Ready;
        w.gx.live_for = Some(LiveQuery {
            note_rel: note.clone(),
            block: 0,
            hash: delu_graph::content_hash(query),
            text: query.to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![LiveHit {
            key: delu_graph::NoteKey::new(&other).expect("a note key"),
            block: 1,
            bytes: 0..10,
            score: 0.9,
            quote: "Cities copy the same parking quota.".to_owned(),
            hit_text: "Cities copy the same parking quota.".to_owned(),
            query_note: delu_graph::NoteKey::new(&note).expect("a note key"),
            query_hash: delu_graph::content_hash(query),
            cut: false,
        }];
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the sheet was never shut"
    );
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "the hits arrive in place, no reopen"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Readiness re-arms the live query: when a build lands the similarity index,
/// the caret paragraph is armed with no edit, so its query runs on the pause
/// timer and the dot lights without more typing.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn graph_ready_rearms_the_live_query(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    use delu_doc::editor::core::{Pos, Selection};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::NeedsDownload));
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        w.reader.window_active = true;
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let end = e.core.text_of(block).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
        });
        w.gx.live_wake = None;
        w.gx.live_for = None;
        w.gx.live_queried = None;
        w.gx.live_hits.clear();
    });
    draw(cx, &ws, (1440., 900.));
    // While the model is still arriving the edit clock arms nothing: the
    // capability gate holds, exactly as it did for the owner mid-download.
    ws.update(cx, |w, cx| w.gx_live_arm(cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.live_wake.is_none()
            && w.gx.live_for.is_none()),
        "mid-download, no arm"
    );
    // The model lands: capability ready, embedder into the graph; the build
    // landing (its Changed event) is the trigger that re-arms.
    set_for_test(Some(MeaningSearch::Ready));
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(64))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
    });
    let mut armed = false;
    for _ in 0..1000 {
        draw(cx, &ws, (1440., 900.));
        armed = ws.read_with(cx, |w, cx| {
            w.graph.read(cx).similar_ready() && w.gx.live_for.is_some()
        });
        if armed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(armed, "readiness armed the caret paragraph with no edit");
    // Returning to the caret arms again too (a build that landed while Settings
    // was up fired its change there, where the Doc gate fails).
    ws.update_in(cx, |w, window, cx| {
        w.gx.live_wake = None;
        w.gx.live_for = None;
        assert!(w.focus_editor(window, cx), "the caret takes focus");
        assert!(w.gx.live_for.is_some(), "returning to the caret re-arms");
    });
    let due = ws
        .read_with(cx, |w, _| w.gx.live_for.as_ref().map(|f| f.due_ms))
        .expect("armed");
    ws.update(cx, |w, cx| w.gx_live_evaluate(due, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.live_queries_run),
        1,
        "the re-armed paragraph queries once"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Owner: a model that fails after the person turned it on says so once,
/// wherever they are: one toast with the sheet's copy, and the Failed phase
/// the sheet and Settings already render.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_failed_model_arrival_toasts_once(cx: &mut TestAppContext) {
    use crate::delu_sync::EmbedPhase;
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, _window, cx| {
        w.sync_embed_failed(crate::delu_sync::embed::LOAD_FAILED_COPY.to_owned(), cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("toaster").is_some(),
        "the failure toasts where the writer is"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.sync.embed.clone()),
        EmbedPhase::Failed(crate::delu_sync::embed::LOAD_FAILED_COPY.to_owned()),
        "the phase the sheet reads"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Connections slice A setup: Parking open, Newsletter linking to it, the listing re-read
/// parsed so the wiki scan names the link (the slice-11 production path).
fn parking_open_with_newsletter_linking(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, String, String) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nQuotas everywhere.\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nFirst para.\n\nSecond para links [[Parking]] here.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the linked-to note")
    });
    let newsletter = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Newsletter")
            .map(|e| e.id.clone())
            .expect("the linking note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    (ws, cx, parking, newsletter)
}

/// Slice A, as amended by slice B (the mini-graph is gone): a tap on a Connections
/// row — panel at 1440, sheet at 390 — previews in place and never navigates: the
/// note, its caret and its scroll do not move. Tapping the row again closes it.
#[gpui::test]
fn tap_never_navigates(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (before_id, before_place) =
        ws.read_with(cx, |w, cx| (w.current.clone(), note_place(w, cx)));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row in the desktop panel");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.current, before_id, "the tap did not navigate");
        assert_eq!(note_place(w, cx), before_place, "note and caret untouched");
        assert!(w.gx.note_connections, "the panel stays open");
    });
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the row expanded its preview in place"
    );
    // a second tap closes the preview, still without navigating
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_none(),
        "the second tap closed the preview"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.current.clone()), before_id);
    // the phone sheet at 390: same gesture, preview in the sheet
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row in the sheet");
    // The live group heads the sheet list and pushes the tension row below the
    // sheet's fold; scroll it into view before tapping (slice D).
    let sheet = cx.debug_bounds("gx-panel-sheet").expect("the sheet");
    let dy = (row.center().y - sheet.origin.y) - px(300.);
    ws.update(cx, |w, cx| {
        w.gx.scroll.set_offset(point(px(0.), -dy));
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row in the sheet");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.current, before_id, "the sheet tap did not navigate");
        assert_eq!(
            note_place(w, cx),
            before_place,
            "the note behind the sheet untouched"
        );
    });
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview expands in the sheet"
    );
}

/// Slice A: Open from a preview goes to the note with the quoted words highlighted; Back
/// restores the note and the panel state it was left in — open, its filter, its scroll and
/// the expanded row.
#[gpui::test]
fn back_restores_panel_state(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    // Thirty notes link to Parking, so the panel's list is far taller than its pane
    // and scroll offsets of -1200/-1250 stand inside it (a short list clamps to 0).
    let mut files: Vec<(String, String)> = vec![(
        "Parking".to_owned(),
        "# Parking\n\nQuotas everywhere.\n".to_owned(),
    )];
    for i in 0..30 {
        files.push((
            format!("Linker {i}"),
            format!("# Linker {i}\n\nLinker {i} links [[Parking]] here.\n"),
        ));
    }
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the linked-to note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    // whichever linker heads the drawn Links list is the one line 0-0 names:
    // entry 0 of the merged per-note entries (either source may head it)
    let first_linker = ws
        .update(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            let rel = w
                .gx_listed(&me, cx)
                .into_iter()
                .find(|(g, _)| *g == crate::delu_graph::ui::note_cards::Group::Links)
                .map(|(_, card)| card.other().as_str().to_owned())
                .expect("a linked card");
            w.entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
        })
        .expect("a linking note heads the list");
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let parking_place = ws.read_with(cx, note_place);
    // The first Linked-here line stands near the top of the list (the duplicate
    // hop rows that once pushed it down the pane are gone), already inside it.
    let line = cx
        .debug_bounds("gx-link-entry-0")
        .expect("the linking note's quoted line");
    cx.simulate_click(line.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let expanded_now = ws.read_with(cx, |w, _| w.gx.expanded.is_some());
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the line previews in place (expanded: {expanded_now}, line at {line:?})"
    );
    // The panel scrolls a little further before Open: Back must bring that scroll
    // back, not the scroll the line was clicked at. The preview stands below the
    // line (Linked here sits down in the Links group), so this scroll keeps it
    // inside the pane. Draw after scrolling so the Open button's bounds are the
    // scrolled ones.
    let open_scroll = -50.;
    ws.update(cx, |w, cx| {
        w.gx.scroll.set_offset(point(px(0.), px(open_scroll)));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let open = cx
        .debug_bounds("gx-preview-open")
        .expect("the preview's Open button");
    cx.simulate_click(open.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(first_linker),
        "Open went to the linking note"
    );
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.current.as_deref(),
            Some(parking.as_str()),
            "Back restored the note"
        );
        assert!(w.gx.note_connections, "Back restored the open panel");
        assert_eq!(
            w.gx.mask,
            crate::delu_graph::ui::PanelFilter::All.mask(),
            "Back leaves the shown types as they were"
        );
        assert_eq!(
            f32::from(w.gx.scroll.offset().y),
            open_scroll,
            "Back restored the panel scroll"
        );
        assert_eq!(note_place(w, cx), parking_place, "the caret came back too");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "Back restored the expanded row's preview"
    );
    crate::design::motion::set_test_level(None);
}

/// Slice A: Esc backs out one layer at a time — the preview first, then the panel or
/// sheet — on the desktop key path and in the phone sheet alike.
#[gpui::test]
fn esc_ladder(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview is open"
    );
    // with a compare card over the preview (slice B's card; the ladder is slice A's),
    // the first Esc closes only the compare, the next the preview, the next the panel
    ws.update(cx, |w, cx| {
        w.gx.expanded.as_mut().expect("the preview").compare = true;
        cx.notify();
    });
    ws.update_in(cx, |w, window, cx| {
        assert!(
            w.close_connections(window, cx),
            "the first Esc is the compare's"
        );
        assert!(w.gx.note_connections, "the panel survives the first Esc");
        assert!(
            w.gx.expanded.is_some(),
            "the preview survives under the closed compare"
        );
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview is still open under the closed compare"
    );
    ws.update_in(cx, |w, window, cx| {
        assert!(
            w.close_connections(window, cx),
            "the second Esc is the preview's"
        );
        assert!(w.gx.note_connections, "the panel survives the second Esc");
    });
    ws.update_in(cx, |w, window, cx| {
        assert!(
            w.close_connections(window, cx),
            "the third Esc is the panel's"
        );
        assert!(!w.gx.note_connections, "the panel closed");
    });
    // the phone sheet: preview first, then the sheet
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row in the sheet");
    // The live group heads the sheet list and pushes the tension row below the
    // sheet's fold; scroll it into view before tapping (slice D).
    let sheet = cx.debug_bounds("gx-panel-sheet").expect("the sheet");
    let dy = (row.center().y - sheet.origin.y) - px(300.);
    ws.update(cx, |w, cx| {
        w.gx.scroll.set_offset(point(px(0.), -dy));
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row in the sheet");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the sheet preview is open"
    );
    ws.update_in(cx, |w, window, cx| {
        assert!(
            w.close_connections_sheet(window, cx),
            "the first Esc in the sheet is the preview's"
        );
        assert!(w.gx.note_connections, "the sheet survives the first Esc");
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-preview").is_none(),
        "the sheet preview closed"
    );
    ws.update_in(cx, |w, window, cx| {
        assert!(
            w.close_connections_sheet(window, cx),
            "the second Esc is the sheet's"
        );
        assert!(!w.gx.note_connections, "the sheet closed");
    });
}

/// Nav audit finding 6: one Esc press closes exactly one Connections layer on the
/// desktop key path. The capture-action handler and the root key listener must not
/// both spend the same press (preview and panel in one Esc).
#[gpui::test]
fn one_esc_closes_one_connections_layer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview is open"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.expanded.is_none(), "the first Esc closes the preview");
        assert!(w.gx.note_connections, "the first Esc also closed the panel");
    });
    ws.update_in(cx, |w, window, cx| {
        w.focus_editor(window, cx);
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "the second Esc closes the panel"
    );
}

/// The Esc spend is keyed to the press, not to a key-up arriving: after the
/// first Esc (simulate_keystrokes sends no key-up) and a focus change off the
/// editor, the next Esc still closes the next layer instead of being
/// swallowed by the previous press's spend.
#[gpui::test]
fn esc_after_a_focus_change_without_keyup_closes_the_next_layer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview is open"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.expanded.is_none(), "the first Esc closes the preview");
        assert!(w.gx.note_connections, "the panel survives the first Esc");
    });
    // The caret leaves the editor for the sidebar's blank space (the part
    // handler takes the keys to the window); no key-up is sent.
    cx.simulate_click(gpui::point(px(100.), px(800.)), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "the second Esc closes the panel"
    );
}

/// The press identity must not repeat when the dispatch path alternates:
/// press 1 spends on the action path (key-bindings preference: the action
/// handler stops, the keydown pass is skipped), press 2 arrives on the
/// keydown path only (character-input preference: listeners run first).
/// The interceptor bumps one counter before both passes, so press 2 is a
/// new identity and closes the next layer instead of being swallowed.
#[gpui::test]
fn esc_on_the_keydown_path_after_an_action_path_press_closes_the_next_layer(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview is open"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.expanded.is_none(), "the first Esc closes the preview");
        assert!(w.gx.note_connections, "the panel survives the first Esc");
    });
    // Press 2 as a character-input keystroke: bindings are skipped and the
    // key listeners run first, with the editor (a text input) focused.
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("escape").expect("escape parses"),
        is_held: false,
        prefer_character_input: true,
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "the keydown-path Esc closes the panel"
    );
}

/// Nav audit finding 3: the Graph node card is a Back layer on the phone (a picked
/// note's sheet; the hover peek is the same ladder on the desktop). Back closes the
/// card and stays in the Graph; the next Back leaves.
#[gpui::test]
fn phone_back_closes_the_graph_card_first(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Place};
    let (ws, cx, _parking, _newsletter) = parking_open_with_newsletter_linking(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    let picked = ws.read_with(cx, |w, _| w.reader.path.clone().expect("the open note"));
    ws.update(cx, |w, cx| {
        w.gx.peek = Some(0);
        w.gx_select(Some(picked), cx);
    });
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(
            !w.gx.picked && w.gx.selected.is_none() && w.gx.peek.is_none(),
            "Back closed the card"
        );
        assert_eq!(w.view, View::Graph);
        assert_eq!(w.nav.here(), Some(&Place::Graph));
        assert_eq!(w.android_back_step(window, cx), BackStep::History);
        w.android_back(window, cx);
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Doc,
        "the next Back leaves the Graph"
    );
}

/// Slice A: Open from a preview lands on the quoted words — the selection covers the
/// quote in its block.
#[gpui::test]
fn open_highlights_the_quote(cx: &mut TestAppContext) {
    let (ws, cx, _parking, newsletter) = parking_open_with_newsletter_linking(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let line = cx
        .debug_bounds("gx-link-entry-0")
        .expect("the linking note's quoted line");
    cx.simulate_click(line.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let open = cx
        .debug_bounds("gx-preview-open")
        .expect("the preview's Open button");
    cx.simulate_click(open.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.current.as_deref(), Some(newsletter.as_str()));
        let ed = w.editor.clone().expect("the opened note's editor");
        let e = ed.read(cx);
        let a = e.core.sel.anchor;
        let h = e.core.sel.head;
        assert_eq!(a.block, h.block, "the selection stands in one block");
        let text = e
            .core
            .text_of(a.block)
            .map(|t| t.text.clone())
            .expect("the block's text");
        assert_eq!(
            text.get(a.offset..h.offset).unwrap_or(""),
            "Second para links Parking here.",
            "Open selected the quoted words"
        );
    });
    // a needle edited away since the preview: no selection, no panic (Open scrolls only)
    let ed = ws.read_with(cx, |w, _| {
        w.editor.clone().expect("the opened note's editor")
    });
    ed.update(cx, |e, _| {
        assert!(
            !e.select_exact_in_block(2, "words that were edited away"),
            "a missing needle is not selected"
        );
        assert!(
            e.select_exact_in_block(2, "Parking"),
            "a present needle in the block is selected"
        );
    });
}

/// An essay with a note alike in the device's eyes, a tension, a note that links here and
/// enough unrelated notes for "alike" to mean something.
fn open_with_a_similar_note(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_with_a_similar_note_and(cx, "")
}

/// The same, with `more` at the end of the open note.
fn open_with_a_similar_note_and<'a>(
    cx: &'a mut TestAppContext,
    more: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let exact = "on every renter in the city";
    let ann = format!(
        r#"{{"type":"created","event_id":"ev1","at":1,"annotation":{{"id":"01QA48CARD00000000000000001","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":40,"end":{}}},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{{"note_id":"01QA48SRC","block_id":"b1","quote":"Tomato plants need sun and water in July."}}]}}}}"#,
        40 + exact.len()
    );
    let mut files = vec![
        (
            "Essay".to_owned(),
            format!("---\ndelu-id: 01QA48SELF\n---\n# Essay\n\n**Parking mandates are a hidden tax** on every renter in the city and they raise rents for housing today.\n{more}"),
        ),
        (
            "Lots".to_owned(),
            "# Lots\n\n**Parking mandates are a hidden tax** on every renter in the city and they raise housing rents too today.\n".to_owned(),
        ),
        (
            "Tomatoes".to_owned(),
            "---\ndelu-id: 01QA48SRC\n---\n# Tomatoes\n\nTomato plants need sun and water in July.\n".to_owned(),
        ),
        (
            "Linker".to_owned(),
            "# Linker\n\nSee [[Essay]] before the orchestra tunes.\n".to_owned(),
        ),
    ];
    for (i, text) in [
        "The orchestra tuned before the violin solo began.",
        "Glaciers carve valleys over many thousands of years.",
        "Sourdough bread rises slowly in a cold kitchen.",
        "The ferry crosses the harbour every half hour.",
        "Chess openings reward patience and careful study.",
        "Rain gardens soak up water from a roof gutter.",
    ]
    .iter()
    .enumerate()
    {
        files.push((format!("Other{i}"), format!("# Other {i}\n\n{text}\n")));
    }
    files.push((
        ".delu/annotations/01QA48SELF.jsonl".to_owned(),
        format!("{ann}\n"),
    ));
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Essay")
            .map(|e| e.id.clone())
            .expect("the open note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    (ws, cx)
}

/// Gives the graph a model and waits for the similar note to land.
fn index_the_similar_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(256))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
    });
    for _ in 0..2000 {
        plain_frame(cx);
        cx.run_until_parked();
        let landed = ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            w.gx_connections(&me, cx)
                .iter()
                .any(|(t, hs)| *t == delu_graph::EdgeType::SimilarTo && !hs.is_empty())
        });
        if landed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Slice B fixture: the open note carries two tensions (to Heavy boots and to Why I
/// quit tracking habits), a [[link]] to the second, and a paragraph word-for-word in
/// Heavy boots so a hashing embedder makes a Similar edge.
fn open_with_tensions_and_a_similar(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let ann = |event: &str, id: &str, exact: &str, at: usize, src: &str, quote: &str| {
        format!(
            r#"{{"type":"created","event_id":"{event}","at":1,"annotation":{{"id":"{id}","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":{at},"end":{}}},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{{"note_id":"{src}","block_id":"b1","quote":"{quote}"}}]}}}}"#,
            at + exact.len()
        )
    };
    let shared =
        "We bought the same heavy boots and walked the same muddy lane every morning for years.";
    let ann1 = ann(
        "ev1",
        "01QA48CARD00000000000000001",
        "Pick the dull tool and keep it for ten years.",
        36,
        "01QA48SRC",
        "I kept the tool for six weeks.",
    );
    let ann2 = ann(
        "ev2",
        "01QA48CARD00000000000000002",
        "Keep the heavy boots for every walk.",
        36,
        "01QA48SRC2",
        "I sold the boots after a week.",
    );
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            format!("---\ndelu-id: 01QA48SELF\n---\n# In defence of boring software\n\nPick the dull tool and keep it for ten years. Keep the heavy boots for every walk. See [[Why I quit tracking habits]].\n\n{shared}\n"),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\ndelu-id: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n".to_owned(),
        ),
        (
            "Essays/Heavy boots".to_owned(),
            format!("---\ndelu-id: 01QA48SRC2\ncreated: 2026-09-20\n---\n# Heavy boots\n\nI sold the boots after a week.\n\nPick the dull tool and keep it for ten years. Keep the heavy boots for every walk. See [[Why I quit tracking habits]].\n\n{shared}\n"),
        ),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{ann1}\n{ann2}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the note with tensions")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    (ws, cx)
}

fn seed_hashing_embedder(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(64))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
        w.gx_open(Mode::Graph, cx);
    });
}

/// Slice B: the panel header's Show in graph opens the Graph page centred on the open
/// note — the current note focused, no edge highlighted, camera fitted.
#[gpui::test]
fn show_in_graph_focuses_current_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let me = ws.read_with(cx, |w, _| w.reader.path.clone().expect("the open note"));
    let show = cx
        .debug_bounds("cx-show-in-graph")
        .expect("the header's Show in graph");
    cx.simulate_click(show.center(), gpui::Modifiers::none());
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        assert_eq!(w.view, View::Graph, "Show in graph opened the Graph page");
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(me.as_str()),
            "the open note is focused"
        );
        assert_eq!(
            w.gx.focus_edge, None,
            "no edge is highlighted from the header"
        );
        assert!(
            w.gx.fit_next,
            "the centre request stands until the next plain open"
        );
        // Item 20: the focused note sits in the middle of the canvas, not at the
        // whole-graph fit's edge.
        let scene = w.gx_scene(cx).expect("the built scene");
        let ix = scene.by_path[me.as_str()];
        let node = scene.nodes[ix as usize].p;
        let cam = w.gx.cam.get().expect("the canvas fitted a camera");
        assert_eq!(
            (cam.x, cam.y),
            (node[0], node[1]),
            "the camera is centred on the focused note"
        );
    });
}

/// Slice B: a preview's Show in graph focuses the other note and highlights the edge
/// back; a manual select clears the highlight; Back restores the note with its panel
/// state intact; the Graph inspector's Open still navigates (select-then-Open).
#[gpui::test]
fn show_in_graph_from_preview_highlights_edge(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let title_id = ws.read_with(cx, |w, _| w.current.clone().expect("the open note"));
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (edge, other) = ws.read_with(cx, |w, _| match &w.gx.expanded {
        Some(p) => match &p.row {
            crate::delu_graph::ui::ExpandedRow::Edge { edge, other } => {
                (edge.clone(), other.clone())
            }
            other_row => panic!("the tension preview row: {other_row:?}"),
        },
        None => panic!("the preview is open"),
    });
    let show = cx
        .debug_bounds("gx-preview-show-graph")
        .expect("the preview's Show in graph");
    cx.simulate_click(show.center(), gpui::Modifiers::none());
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        assert_eq!(w.view, View::Graph, "the Graph page opened");
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(other.as_str()),
            "the previewed note is focused"
        );
        assert_eq!(
            w.gx.focus_edge.as_ref(),
            Some(&edge),
            "the previewed edge stays highlighted"
        );
        let scene = w.gx_scene(cx).expect("the built scene");
        let mark = w
            .gx_edge_mark(&scene, &edge)
            .expect("the focused edge marks its scene line");
        assert_eq!(mark.nodes.len(), 2, "two notes marked: {mark:?}");
        assert_eq!(mark.edges.len(), 1, "one edge marked: {mark:?}");
        let line = &scene.edges[mark.edges[0] as usize];
        assert!(
            line.rels.iter().any(|(_, id)| id == &edge),
            "the marked scene line carries the previewed edge"
        );
        let me = w.reader.path.clone().expect("the open note");
        w.gx_select(Some(me), cx);
        assert_eq!(
            w.gx.focus_edge, None,
            "gx_select cleared the edge highlight"
        );
    });
    // The manual pick opened the card: the first close takes it, the next leaves.
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Graph, "the first close took the card");
        assert!(!w.gx.picked, "the pick is cleared");
    });
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "Back returned to the note");
        assert_eq!(w.current.as_deref(), Some(title_id.as_str()));
        assert!(w.gx.note_connections, "Back restored the open panel");
        assert!(
            w.gx.expanded.is_some(),
            "Back restored the expanded preview"
        );
    });
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the preview stands again after Back"
    );
    ws.update(cx, |w, cx| {
        w.gx_show_in_graph(Some(other.clone()), Some(edge.clone()), cx)
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_open_note(&other, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "the inspector's Open navigated");
        assert_ne!(
            w.current.as_deref(),
            Some(title_id.as_str()),
            "Open landed on the selected note"
        );
    });
}

/// Slice B: one list in spec order (Tensions, Proposed, Related, Links, Similar
/// passages) behind filter chips, no compass and no Graph tab anywhere, the similar
/// row's bar with no numeric score, at desktop and phone widths alike.
#[gpui::test]
fn panel_order_and_chips(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_similar_note(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    index_the_similar_note(&ws, cx);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("cx-seg-Graph").is_none(),
        "no Graph tab on the panel"
    );
    assert!(
        cx.debug_bounds("gx-compass-node-0").is_none(),
        "no mini-graph compass in the panel"
    );
    for chip in [
        "cx-filter-All",
        "cx-filter-Tensions",
        "cx-filter-Similar",
        "cx-filter-Links",
    ] {
        assert!(cx.debug_bounds(chip).is_some(), "the {chip} filter chip");
    }
    assert!(
        cx.debug_bounds("cx-filter-Live").is_none(),
        "no Live chip: near passages are Related items"
    );
    let sim_hops = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_connections(&me, cx)
            .iter()
            .filter(|(t, _)| *t == delu_graph::EdgeType::SimilarTo)
            .map(|(_, hs)| hs.len())
            .sum::<usize>()
    });
    assert!(
        cx.debug_bounds("gx-similar-row-0").is_some(),
        "the similar card shows (similar hops: {sim_hops})"
    );
    let tensions = cx
        .debug_bounds("gx-group-tensions")
        .expect("the Tensions heading");
    let links = cx
        .debug_bounds("gx-group-links")
        .expect("the Links heading");
    let similar = cx
        .debug_bounds("gx-group-similar")
        .expect("the Similar heading");
    assert!(
        tensions.origin.y < similar.origin.y && similar.origin.y < links.origin.y,
        "group order Tensions, Similar, Links: {tensions:?} {links:?} {similar:?}"
    );
    let chip = cx
        .debug_bounds("cx-filter-Tensions")
        .expect("the Tensions chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.mask),
        crate::delu_graph::ui::PanelFilter::Tensions.mask()
    );
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "tensions shown"
    );
    assert!(
        cx.debug_bounds("gx-group-links").is_none(),
        "Links filtered out"
    );
    assert!(
        cx.debug_bounds("gx-group-similar").is_none(),
        "Similar filtered out"
    );
    let chip = cx.debug_bounds("cx-filter-All").expect("the All chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-group-similar").is_some(),
        "All restores every group"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    assert!(
        cx.debug_bounds("cx-seg-Graph").is_none(),
        "no Graph tab on the phone sheet"
    );
    let chip = cx
        .debug_bounds("cx-filter-Links")
        .expect("the Links chip in the sheet");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-group-links").is_some(),
        "Links shown in the sheet"
    );
    assert!(
        cx.debug_bounds("gx-group-tensions").is_none(),
        "Tensions filtered out in the sheet"
    );
}

/// Connections-panel fixture (counts/redraw tests): the open note carries one
/// confirmed tension (to Why I quit tracking habits) and a [[link]] to it, a
/// paragraph word-for-word in Heavy boots (a Similar edge under the hashing
/// embedder), and two proposed relations in the decision log — a pulls-against
/// to Heavy boots and a supports to Why I quit tracking habits.
fn open_panel_fixture(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_panel_fixture_with(cx, ("pulls_against", delu_graph::EdgeType::PullsAgainst))
}

/// The same, with the relation Delu found for Heavy boots, which nobody linked, as given.
fn open_panel_fixture_with<'a>(
    cx: &'a mut TestAppContext,
    heavy: (&str, delu_graph::EdgeType),
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let ann = |event: &str, id: &str, exact: &str, src: &str, quote: &str| {
        format!(
            r#"{{"type":"created","event_id":"{event}","at":1,"annotation":{{"id":"{id}","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":36,"end":{}}},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{{"note_id":"{src}","block_id":"b1","quote":"{quote}"}}]}}}}"#,
            36 + exact.len()
        )
    };
    let ann1 = ann(
        "ev1",
        "01QA48CARD00000000000000001",
        "Pick the dull tool and keep it for ten years.",
        "01QA48SRC",
        "I kept the tool for six weeks.",
    );
    let shared =
        "We bought the same heavy boots and walked the same muddy lane every morning for years.";
    let self_text = format!(
        "---\ndelu-id: 01QA48SELF\n---\n# In defence of boring software\n\nPick the dull tool and keep it for ten years. Keep the heavy boots for every walk. See [[Why I quit tracking habits]].\n\n{shared}\n"
    );
    let why_text = "---\ndelu-id: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n".to_owned();
    let heavy_text = format!(
        "---\ndelu-id: 01QA48SRC2\ncreated: 2026-09-20\n---\n# Heavy boots\n\nI sold the boots after a week.\n\nPick the dull tool and keep it for ten years. Keep the heavy boots for every walk. See [[Why I quit tracking habits]].\n\n{shared}\n"
    );
    let quote = |text: &str, exact: &str, note: &str| {
        let start = text.find(exact).expect("the quote stands in its note");
        serde_json::json!({
            "note": note, "block": 1,
            "anchor": {"exact": exact, "prefix": "", "suffix": "", "start": start, "end": start + exact.len()},
            "cut": false,
        })
    };
    let proposed = |eid: &str,
                    ty: &str,
                    tyv: delu_graph::EdgeType,
                    a: &str,
                    b: &str,
                    qa: &str,
                    qb: &str,
                    ta: &str,
                    tb: &str,
                    reason: &str| {
        serde_json::json!({
            "ev": "proposed", "eid": eid,
            "edge": delu_graph::EdgeId::derive(tyv, a, b, "").as_str(),
            "type": ty, "a": a, "b": b,
            "evidence": [quote(ta, qa, a), quote(tb, qb, b)],
            "by": "ai", "model": "mock", "reason": reason, "confidence": 8000,
            "basis": crate::delu_graph::build::passage_basis(
                delu_graph::content_hash(qa), delu_graph::content_hash(qb)),
            "at": 2,
        })
        .to_string()
    };
    let rel1 = proposed(
        "evp1",
        heavy.0,
        heavy.1,
        "Essays/In defence of boring software.md",
        "Essays/Heavy boots.md",
        "Pick the dull tool and keep it for ten years.",
        "I sold the boots after a week.",
        &self_text,
        &heavy_text,
        "The boots paragraph pulls against the dull-tool rule.",
    );
    let rel2 = proposed(
        "evp2",
        "supports",
        delu_graph::EdgeType::Supports,
        "Essays/In defence of boring software.md",
        "Essays/Why I quit tracking habits.md",
        "Keep the heavy boots for every walk.",
        "I kept the tool for six weeks.",
        &self_text,
        &why_text,
        "The tool note backs the keep-it-for-years rule.",
    );
    let files = [
        ("Essays/In defence of boring software".to_owned(), self_text),
        ("Essays/Why I quit tracking habits".to_owned(), why_text),
        ("Essays/Heavy boots".to_owned(), heavy_text),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{ann1}\n"),
        ),
        (
            ".delu/graph/relations.jsonl".to_owned(),
            format!("{rel1}\n{rel2}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the open note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    (ws, cx)
}

/// Bounds by a runtime selector (the test context's own takes `&'static str`).
fn bounds_of(cx: &mut VisualTestContext, sel: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.update(|window, _| window.debug_bounds(sel))
}

/// A panel-open window over `files` with `title`'s note open and the graph
/// built (the counts test's path): entries listing settles parsed first, so
/// the backlink scan and the graph hops both see every note.
fn open_link_panel<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
    title: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open_files(cx, files);
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == title)
            .map(|e| e.id.clone())
            .expect("the open note is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    seed_hashing_embedder(&ws, cx);
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    (ws, cx)
}

/// The open note moved to another folder is asked for under its new path at once: its panel read
/// "Nothing here yet" until the next edit (beta check on a Mac, 26 Dec 2026).
#[gpui::test]
fn the_open_note_keeps_its_links_when_it_moves(cx: &mut TestAppContext) {
    let files = [
        ("Plans/Parking", "See [[Newsletter]] for the rest.\n"),
        ("Plans/Newsletter", "Back to [[Parking]].\n"),
        ("Trips/Keep", "Words.\n"),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let (ws, cx) = open_link_panel(cx, &files, "Parking");
    let links = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            (w.gx_panel_counts(&me, cx).links, me)
        })
    };
    assert_eq!(links(cx), (1, "Plans/Parking.md".to_owned()));

    ws.update(cx, |w, cx| {
        let at = |rel: &str| {
            let e = w.entries.iter().find(|e| e.meta.rel == rel);
            e.expect("listed").key()
        };
        let (note, trips) = (at("Plans/Parking.md"), at("Trips"));
        w.move_keys(&[note], Some(trips), cx);
    });
    cx.run_until_parked();
    assert_eq!(links(cx), (1, "Trips/Parking.md".to_owned()), "at once");
    crate::clock::advance(std::time::Duration::from_secs(5));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    assert_eq!(links(cx).0, 1, "and once the graph was built again");

    let undone = cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo"));
    assert!(undone, "the message has Undo");
    cx.run_until_parked();
    assert_eq!(links(cx), (1, "Plans/Parking.md".to_owned()), "undone");
}

/// Links lists one entry per linking note (owner, 15 Dec 2026): the graph hop
/// and the Linked-here line for the same note used to render twice and count
/// twice. Several lines from one note stay in its entry; a note linked both
/// ways is one entry saying so.
#[gpui::test]
fn links_group_lists_one_entry_per_linking_note(cx: &mut TestAppContext) {
    let plain = "# Parking\n\nQuotas everywhere.\n".to_owned();
    fn case(
        cx: &mut TestAppContext,
        files: Vec<(String, String)>,
    ) -> (
        Entity<Workspace>,
        &mut VisualTestContext,
        crate::delu_graph::ui::PanelCounts,
        Vec<crate::delu_graph::ui::panel::LinkEntry>,
    ) {
        let (ws, cx) = open_link_panel(cx, &files, "Parking");
        let (counts, entries) = ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            let entries = w.gx_link_entries(&me, cx);
            (w.gx_panel_counts(&me, cx), entries)
        });
        (ws, cx, counts, entries)
    }
    // None: no links anywhere.
    let (ws, cx, counts, entries) = case(
        cx,
        vec![
            ("Parking".to_owned(), plain.clone()),
            (
                "Other".to_owned(),
                "# Other\n\nNothing links anywhere.\n".to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 0, "no links: {counts:?}");
    assert!(entries.is_empty());
    assert!(
        cx.debug_bounds("gx-group-links").is_none(),
        "no Links group"
    );
    let _ = &ws;
    // One incoming link: one entry, one line.
    let (ws, cx, counts, entries) = case(
        cx,
        vec![
            ("Parking".to_owned(), plain.clone()),
            (
                "Other".to_owned(),
                "# Other\n\nSecond para links [[Parking]] here.\n".to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 1, "one linking note: {counts:?}");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].incoming && !entries[0].outgoing);
    assert!(
        cx.debug_bounds("gx-link-entry-0").is_some(),
        "the one entry"
    );
    let _ = &ws;
    // Two notes link here: two entries.
    let (ws, cx, counts, entries) = case(
        cx,
        vec![
            ("Parking".to_owned(), plain.clone()),
            (
                "Other".to_owned(),
                "# Other\n\nLinks [[Parking]] here.\n".to_owned(),
            ),
            (
                "Third".to_owned(),
                "# Third\n\nAlso links [[Parking]] here.\n".to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 2, "two linking notes: {counts:?}");
    assert_eq!(entries.len(), 2);
    assert!(cx.debug_bounds("gx-link-entry-0").is_some());
    assert!(cx.debug_bounds("gx-link-entry-1").is_some());
    assert!(cx.debug_bounds("gx-link-entry-2").is_none());
    let _ = &ws;
    // Two lines from one note: still one card.
    let (ws, cx, counts, entries) = case(
        cx,
        vec![
            ("Parking".to_owned(), plain.clone()),
            (
                "Other".to_owned(),
                "# Other\n\nFirst link [[Parking]] here.\n\nSecond link [[Parking]] there.\n"
                    .to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 1, "one note, two lines: {counts:?}");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].lines.len(), 2, "both lines stay in the entry");
    assert!(cx.debug_bounds("gx-link-entry-0").is_some());
    let _ = &ws;
    // Linked both ways: one entry, saying so.
    let (ws, cx, counts, entries) = case(
        cx,
        vec![
            (
                "Parking".to_owned(),
                "# Parking\n\nQuotas everywhere, see [[Other]].\n".to_owned(),
            ),
            (
                "Other".to_owned(),
                "# Other\n\nLinks [[Parking]] here.\n".to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 1, "both ways is still one entry: {counts:?}");
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0].incoming && entries[0].outgoing,
        "the entry knows both directions"
    );
    assert!(cx.debug_bounds("gx-link-entry-0").is_some());
    let _ = &ws;
    // An embed of this note: one entry.
    let (_ws, cx, counts, entries) = case(
        cx,
        vec![
            ("Parking".to_owned(), plain),
            (
                "Other".to_owned(),
                "# Other\n\nEmbedded below.\n\n![[Parking]]\n".to_owned(),
            ),
        ],
    );
    assert_eq!(counts.links, 1, "one embed: {counts:?}");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].incoming);
    assert!(
        cx.debug_bounds("gx-link-entry-0").is_some(),
        "the embed entry"
    );
}

/// Review High: two notes citing the same source and nothing else still show
/// it — one "Same source" card under Related, counted — and the card never
/// hides a near passage from the same note.
#[gpui::test]
fn shared_citations_stand_under_related_and_never_hide_a_near_hit(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let url = "https://example.com/parking-paper";
    let files = vec![
        (
            "Parking".to_owned(),
            format!("# Parking\n\nQuotas everywhere {url}.\n"),
        ),
        (
            "Other".to_owned(),
            format!("# Other\n\nThe study at {url} settles it.\n"),
        ),
    ];
    let (ws, cx) = open_link_panel(cx, &files, "Parking");
    let (counts, cites) = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        (w.gx_panel_counts(&me, cx), w.gx_cites(&me, cx).clone())
    });
    assert_eq!(cites.len(), 1, "one shared source");
    assert_eq!(counts.similar, 1, "the cite row counts: {counts:?}");
    assert_eq!(counts.all, 1, "and nowhere else: {counts:?}");
    let other_rel = cites[0].others[0].other.as_str().to_owned();
    let card = format!("gx-cite-card-{}", cites[0].source);
    let card_b = bounds_of(cx, &card).expect("the Same source card");
    let src_b = bounds_of(cx, &format!("gx-cite-source-{}", cites[0].source))
        .expect("the short source line");
    assert!(
        f32::from(src_b.origin.x) >= f32::from(card_b.origin.x)
            && f32::from(src_b.origin.x + src_b.size.width)
                <= f32::from(card_b.origin.x + card_b.size.width) + 1.,
        "the source stays inside the card: source {src_b:?} card {card_b:?}"
    );
    let open_sel = format!("gx-cite-open-{}-{other_rel}", cites[0].source);
    let open_b = bounds_of(cx, &open_sel).expect("the card's Open button");
    cx.simulate_click(open_b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (current, selected) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the opened note's editor");
        let e = ed.read(cx);
        let text = e
            .core
            .text_of(e.core.sel.head.block)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        (w.current.clone(), text)
    });
    let other_id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == other_rel)
            .map(|e| e.id.clone())
            .expect("the other note")
    });
    assert_eq!(current, Some(other_id), "Open lands on the other note");
    assert!(
        selected.contains("example.com/parking-paper"),
        "at the citation itself: {selected:?}"
    );
    // Back on the first note for the near-hit half below.
    ws.update_in(cx, |w, window, cx| {
        let me_id = w
            .entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the first note");
        w.open(&me_id, window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    // A near hit from the same note stands beside it, never hidden by it.
    let (note, other) = ws.read_with(cx, |w, _| {
        let note = w.reader.path.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .find(|e| e.meta.rel != note)
            .map(|e| e.meta.rel.clone())
            .expect("a second note");
        (note, other)
    });
    let query = "Quotas everywhere https://example.com/parking-paper.";
    ws.update(cx, |w, cx| {
        w.gx.live_for = Some(LiveQuery {
            note_rel: note.clone(),
            block: 0,
            hash: delu_graph::content_hash(query),
            text: query.to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![LiveHit {
            key: delu_graph::NoteKey::new(&other).expect("a note key"),
            block: 1,
            bytes: 0..10,
            score: 0.9,
            quote: "The study settles it.".to_owned(),
            hit_text: "The study settles it.".to_owned(),
            query_note: delu_graph::NoteKey::new(&note).expect("a note key"),
            query_hash: delu_graph::content_hash(query),
            cut: false,
        }];
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "the near card shows"
    );
    assert!(
        bounds_of(cx, &card).is_some(),
        "the Same source card still shows beside it"
    );
    let counts = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        w.gx_panel_counts(&me, cx)
    });
    assert_eq!(counts.similar, 2, "cite row + near card: {counts:?}");
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Review round 6: three notes on one source share one card (the source
/// once, each note its own row), and the card counts once — the same number
/// in the chip, All, the top bar and the Graph, all of which read
/// `gx_panel_counts`. A long address stays inside the card.
#[gpui::test]
fn one_same_source_card_with_three_notes_counts_once(cx: &mut TestAppContext) {
    let url = "https://example.com/a/very/long/path/to/a/study/of/parking/quotas/everywhere";
    let files: Vec<(String, String)> = [
        (
            "Parking",
            "Blue badges and kerbside plans dominate the council meeting this week. Residents argue about permits while shopkeepers worry about deliveries and evening trade.",
        ),
        (
            "Alpha",
            "Sourdough starters need feeding every morning or they sulk and sour. A warm kitchen corner, a clean jar, and patience make the crumb open and sing.",
        ),
        (
            "Beta",
            "Ferries to the island leave twice a day in winter and the crossing turns rough. Pack layers, book the early sailing, and expect gulls to follow the wake.",
        ),
        (
            "Gamma",
            "The allotment rota covers Saturdays through October and the shed roof leaks. Bring gloves for bramble clearing and label the bean rows before sowing.",
        ),
    ]
    .iter()
    .map(|(t, body)| (t.to_string(), format!("# {t}\n\n{body}\n\n{t} cites {url} here.\n")))
    .collect();
    let (ws, cx) = open_link_panel(cx, &files, "Parking");
    let (counts, cites, similar) = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let similar = w
            .gx_listed(&me, cx)
            .iter()
            .filter(|(_, card)| {
                crate::delu_graph::ui::note_cards::in_filter(
                    card,
                    crate::delu_graph::ui::PanelFilter::Similar.mask(),
                )
            })
            .count();
        (
            w.gx_panel_counts(&me, cx),
            w.gx_cites(&me, cx).clone(),
            similar,
        )
    });
    assert_eq!(cites.len(), 1, "one shared source: {cites:?}");
    assert_eq!(cites[0].others.len(), 3, "three sharing notes");
    // One card with three notes counts as ONE item (the same number in the
    // chip, All, the top bar and the Graph — all read gx_panel_counts); any
    // similar cards are the only other Related rows here.
    assert_eq!(
        counts.similar - similar,
        1,
        "the card counts once: {counts:?} (similar cards: {similar})"
    );
    assert_eq!(counts.all, counts.similar, "in All too: {counts:?}");
    assert!(
        bounds_of(cx, "gx-group-similar").is_some(),
        "a shared source stands under the one Similar heading"
    );
    assert_eq!(
        counts.tensions + counts.links,
        0,
        "nothing else: {counts:?}"
    );
    let card = format!("gx-cite-card-{}", cites[0].source);
    let card_b = bounds_of(cx, &card).expect("the one card");
    let src_b = bounds_of(cx, &format!("gx-cite-source-{}", cites[0].source))
        .expect("the source line, once");
    assert!(
        f32::from(src_b.origin.x + src_b.size.width)
            <= f32::from(card_b.origin.x + card_b.size.width) + 1.,
        "the long source stays inside the card: source {src_b:?} card {card_b:?}"
    );
    for o in &cites[0].others {
        let sel = format!("gx-cite-note-{}-{}", cites[0].source, o.other.as_str());
        assert!(
            bounds_of(cx, &sel).is_some(),
            "row for {}",
            o.other.as_str()
        );
    }
    // Each row opens its own note at the citation.
    let beta = cites[0]
        .others
        .iter()
        .find(|o| o.other.as_str().contains("Beta"))
        .expect("Beta shares the source");
    let beta_sel = format!("gx-cite-note-{}-{}", cites[0].source, beta.other.as_str());
    let b = bounds_of(cx, &beta_sel).expect("Beta's row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let beta_id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == beta.other.as_str())
            .map(|e| e.id.clone())
            .expect("Beta's entry")
    });
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(beta_id),
        "Beta's row opened Beta"
    );
}

/// Review Medium: keyboard focus stays on the card it was on when a result
/// lands above it — the ring follows the card's identity, not its list index.
#[gpui::test]
fn focus_stays_on_the_card_when_a_result_lands_above_it(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let files: Vec<(String, String)> = ["Parking", "Alpha", "Beta", "Gamma"]
        .iter()
        .map(|t| (t.to_string(), format!("# {t}\n\n{t} text about quotas.\n")))
        .collect();
    let (ws, cx) = open_link_panel(cx, &files, "Parking");
    let hit = |rel: &str, text: &str| LiveHit {
        key: delu_graph::NoteKey::new(rel).expect("a note key"),
        block: 1,
        bytes: 0..10,
        score: 0.9,
        quote: text.to_owned(),
        hit_text: text.to_owned(),
        query_note: delu_graph::NoteKey::new("Parking").expect("a note key"),
        query_hash: 0,
        cut: false,
    };
    let (me, alpha, beta, gamma) = ws.read_with(cx, |w, _| {
        let rel = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.meta.rel.clone())
                .expect("the note")
        };
        (
            w.reader.path.clone().expect("the open note"),
            rel("Alpha"),
            rel("Beta"),
            rel("Gamma"),
        )
    });
    ws.update(cx, |w, cx| {
        w.gx.live_for = Some(LiveQuery {
            note_rel: me.clone(),
            block: 0,
            hash: 0,
            text: "quotas".to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![
            hit(&alpha, "Alpha text about quotas."),
            hit(&beta, "Beta text about quotas."),
        ];
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let picked_note = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.gx.expanded.as_ref().map(|p| match &p.row {
                crate::delu_graph::ui::ExpandedRow::Live { note, .. } => note.clone(),
                other => format!("{other:?}"),
            })
        })
    };
    // Tab to Beta's card (the reviewer's flow): Enter probes the focused card,
    // Escape unpicks a wrong one, and the filter/panel are restored after each
    // probe so a button the probe activated cannot hide the cards.
    let mut tabbed_to_beta = false;
    for _ in 0..40 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        if picked_note(&ws, cx).as_deref() == Some(beta.as_str()) {
            tabbed_to_beta = true;
            break;
        }
        ws.update(cx, |w, cx| {
            w.gx.mask = crate::delu_graph::ui::PanelFilter::All.mask();
            w.gx.note_connections = true;
            cx.notify();
        });
        if ws.read_with(cx, |w, _| w.gx.expanded.is_some()) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            draw(cx, &ws, (1440., 900.));
        }
    }
    assert!(tabbed_to_beta, "tabbing reached Beta's card");
    // A better hit lands above Beta: the pick (and its actions) stay on Beta,
    // and so does the focus ring — Enter must still act on Beta's card.
    ws.update(cx, |w, cx| {
        w.gx.live_hits
            .insert(0, hit(&gamma, "Gamma text about quotas."));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        picked_note(&ws, cx).as_deref(),
        Some(beta.as_str()),
        "the picked card is still Beta after the landing"
    );
    // Unpick (focus stays on the card), then Enter: it must pick Beta again,
    // the card that held focus — not whichever card now sits at its old index.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        picked_note(&ws, cx),
        None,
        "Escape unpicked without moving focus"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        picked_note(&ws, cx).as_deref(),
        Some(beta.as_str()),
        "Enter picked Beta, the card that held focus"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Review Medium: "Up to date" is true — pending rechecks say so, and a running
/// check comes before an old error in the footer.
#[gpui::test]
fn the_footer_says_checking_before_an_old_error_and_pending_first(cx: &mut TestAppContext) {
    let (ws, cx) = open_panel_fixture(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let pending = ws.read_with(cx, |w, cx| w.graph.read(cx).status().pending_recheck);
    assert!(pending, "no current-version check has landed yet");
    ws.update(cx, |w, cx| {
        w.graph
            .update(cx, |g, _| g.set_footer_state_for_test(true, true));
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-foot-dot").is_some(),
        "checking shows its working dot"
    );
    assert!(
        cx.debug_bounds("gx-foot-retry").is_none(),
        "no Try again while a check runs"
    );
    ws.update(cx, |w, cx| {
        w.graph
            .update(cx, |g, _| g.set_footer_state_for_test(true, false));
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-foot-retry").is_some(),
        "the old error returns when nothing is checking"
    );
}

/// Review Low: another note's panel starts at the top, not mid-list.
#[gpui::test]
fn another_note_starts_its_panel_at_the_top(cx: &mut TestAppContext) {
    let (ws, cx) = open_panel_fixture(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.gx.scroll.set_offset(point(px(0.), px(-300.)));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let other_id = ws.read_with(cx, |w, _| {
        let cur = w.current.clone();
        w.entries
            .iter()
            .find(|e| Some(&e.id) != cur.as_ref())
            .map(|e| e.id.clone())
            .expect("another note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&other_id, window, cx));
    draw(cx, &ws, (1440., 900.));
    let y = ws.read_with(cx, |w, _| f32::from(w.gx.scroll.offset().y));
    assert_eq!(y, 0., "the other note's panel starts at the top");
}

/// One word for one thing (owner, 16 Dec 2026): the list's chip and the Graph's filter
/// chip say "Similar"; the relation on a card and in the table stays "Similar topic".
#[test]
fn the_chip_the_heading_and_the_graph_filter_say_similar() {
    use crate::delu_graph::ui::{PanelFilter, scene::Filter};
    assert_eq!(PanelFilter::Similar.label(), "Similar");
    assert_eq!(Filter::Similar.chip(), PanelFilter::Similar.label());
    assert_eq!(Filter::Similar.label(), "Similar topic");
}

/// A relation Delu found between notes nobody linked stays under Similar, by its own name.
#[gpui::test]
fn a_found_agreement_nobody_linked_is_under_similar(cx: &mut TestAppContext) {
    let (ws, cx) = open_panel_fixture_with(cx, ("supports", delu_graph::EdgeType::Supports));
    draw_until_graph_built(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (counts, word) = ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let word = w
            .gx_listed(&me, cx)
            .iter()
            .find(|(_, c)| c.other().as_str() == "Essays/Heavy boots.md")
            .map(|(_, c)| c.word());
        (w.gx_panel_counts(&me, cx), word)
    });
    assert_eq!(word, Some(delu_graph::CardWord::Agrees));
    assert_eq!(
        (counts.all, counts.tensions, counts.similar, counts.links),
        (2, 1, 1, 0),
        "{counts:?}"
    );
    let found = "gx-card-line-Essays/Heavy boots.md";
    for (chip, shown) in [
        ("cx-filter-Similar", true),
        ("cx-filter-Links", false),
        ("cx-filter-Tensions", false),
    ] {
        let b = cx.debug_bounds(chip).expect("the chip");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert_eq!(cx.debug_bounds(found).is_some(), shown, "{chip}");
    }
}

/// With Tensions switched off in the Graph, its side card lists no tension, linked or not.
#[gpui::test]
fn tensions_off_in_the_graph_takes_them_off_the_side_card(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::{ALL_ON, Filter};
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    pick_the_marked_note(cx, &ws);
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "the side card of the picked note lists its tension"
    );
    ws.update(cx, |w, cx| {
        w.gx.mask = ALL_ON & !Filter::Pulls.bit();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gx-group-tensions").is_none());
}

/// Loose notes on a phone fit the screen: a sheet as wide as the window, its help line
/// wrapped inside it and each heading's count at the far end of its row.
#[gpui::test]
fn loose_notes_fit_a_phone(cx: &mut TestAppContext) {
    let files = [
        ("Parking", "# Parking\n\nSee [[Newsletter]].\n"),
        ("Newsletter", "# Newsletter\n\nWeekly.\n"),
        ("Boots", "# Boots\n\nNothing points here.\n"),
        ("Shoes", "# Shoes\n\nNor here.\n"),
    ]
    .map(|(a, b)| (a.to_owned(), b.to_owned()));
    let (ws, cx) = open_files(cx, &files);
    for size in [(390., 844.), (360., 740.)] {
        ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
        draw_graph_until_ready(cx, &ws, size);
        ws.update(cx, |w, cx| w.gx_open_loose(cx));
        draw(cx, &ws, size);
        let sheet = cx.debug_bounds("gx-loose").expect("the sheet");
        assert!(
            sheet.left() >= px(0.) && sheet.right() <= px(size.0),
            "{size:?}: {sheet:?}"
        );
        assert_eq!(sheet.size.width, px(size.0), "as wide as the screen");
        let end = cx.debug_bounds("gx-loose-hint-end").expect("the last word");
        assert!(
            end.right() <= sheet.right() - px(16.) + px(0.5),
            "{size:?}: the help line runs out of the sheet: {end:?}"
        );
        let count = cx.debug_bounds("gx-lh-count-0").expect("the first count");
        assert!(
            (sheet.right() - count.right() - px(16.)).abs() <= px(1.),
            "{size:?}: the count sits at the far end: {count:?} in {sheet:?}"
        );
    }
}

/// A quote too long for its lines ends with an ellipsis inside the card, in the Connections
/// panel and in the Graph's side card, at the panel's width.
#[gpui::test]
fn clamped_quotes_end_with_an_ellipsis(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::panel::drawn_quotes;
    let long = "We build for the commuter at full speed and the shopper at full wallet, and we \
                never build for the person at no speed at all, who wants a bench and the shade \
                of a tree and nothing to buy. "
        .repeat(3);
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]] for the rest.\n".to_owned(),
        ),
        ("Newsletter".to_owned(), format!("# Newsletter\n\n{long}\n")),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the note is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw_until_graph_built(cx, &ws, (1440., 900.));
    for graph in [false, true] {
        drawn_quotes::take();
        ws.update(cx, |w, cx| {
            if graph {
                w.gx_open(Mode::Graph, cx);
            } else {
                w.view = View::Doc;
                w.gx.note_connections = true;
                cx.notify();
            }
        });
        if graph {
            draw_graph_until_ready(cx, &ws, (1440., 900.));
            pick_the_marked_note(cx, &ws);
        }
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        let cut: Vec<_> = drawn_quotes::take()
            .into_iter()
            .filter(|(source, ..)| source.len() > 200)
            .collect();
        assert!(!cut.is_empty(), "graph {graph}: the long quote is drawn");
        for (_, lines, layout) in cut {
            let shown = layout.text();
            assert!(shown.ends_with('\u{2026}'), "graph {graph}: {shown:?}");
            // where the ellipsis ends: inside the quote's own box, on its last line at most
            let end = layout
                .position_for_index(shown.len())
                .expect("the end of the quote is laid out");
            let (room, line_height) = (layout.bounds(), layout.line_height());
            assert!(
                end.x <= room.right() + px(0.5),
                "graph {graph}: the ellipsis of {shown:?} is past the edge"
            );
            assert!(
                end.y < room.top() + line_height * lines as f32,
                "graph {graph}: more than {lines} lines"
            );
        }
    }
}

/// The first-visit card does not say Delu finds agreeing notes while no AI is set up.
#[gpui::test]
fn the_first_visit_card_claims_no_ai_without_one(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..12)
        .map(|i| {
            (
                format!("Note {i}"),
                format!("# Note {i}\n\nSee [[Note {}]].\n", (i + 1) % 12),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gx-onboarding").is_some(), "the card is up");
    assert!(
        cx.debug_bounds(
            "Each line says how two notes connect. Wrong? Change it on the line's card."
        )
        .is_some(),
        "it speaks of the lines alone"
    );
}

/// Filters tell the truth: every card sits under one chip, All is the sum of the others,
/// and the header, the chips and the top bar's chip read one count function and agree.
#[gpui::test]
fn panel_filters_union_and_counts_agree(cx: &mut TestAppContext) {
    let (ws, cx) = open_panel_fixture(cx);
    seed_hashing_embedder(&ws, cx);
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    for _ in 0..2000 {
        let indexed = ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            w.gx_connections(&me, cx)
                .iter()
                .any(|(t, hs)| *t == delu_graph::EdgeType::SimilarTo && !hs.is_empty())
        });
        if indexed {
            break;
        }
        draw(cx, &ws, (1440., 900.));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (counts, chip) = ws.update(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        (
            w.gx_panel_counts(&me, cx),
            w.gx_chip(cx).expect("the top bar chip"),
        )
    });
    // One card per note, with one home: the linked note that disagrees is a tension.
    assert_eq!(
        (counts.all, counts.tensions, counts.similar, counts.links),
        (2, 2, 0, 0),
        "{counts:?}"
    );
    assert_eq!(
        chip,
        (counts.all, counts.tensions),
        "the top bar chip agrees with the header and chips"
    );
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "All shows the tensions"
    );
    assert!(
        cx.debug_bounds("gx-group-near").is_none(),
        "no near hits: no Near heading (an empty group has none)"
    );
    let click = |cx: &mut VisualTestContext, chip: &'static str| {
        let b = cx.debug_bounds(chip).expect("the chip");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
    };
    let linked = "gx-card-line-Essays/Why I quit tracking habits.md";
    let found = "gx-card-line-Essays/Heavy boots.md";
    click(cx, "cx-filter-Tensions");
    assert!(cx.debug_bounds(linked).is_some() && cx.debug_bounds(found).is_some());
    click(cx, "cx-filter-Similar");
    assert!(cx.debug_bounds(linked).is_none() && cx.debug_bounds(found).is_none());
    click(cx, "cx-filter-Links");
    assert!(
        cx.debug_bounds(linked).is_none() && cx.debug_bounds(found).is_none(),
        "a tension is under Tensions only, linked or not"
    );
    assert!(cx.debug_bounds("gx-group-tensions").is_none());
    click(cx, "cx-filter-All");
    assert!(
        cx.debug_bounds(linked).is_some() && cx.debug_bounds(found).is_some(),
        "All restores every card"
    );
}

/// An empty filter says what is empty there (owner, 15 Dec 2026), never that
/// the note has no connections at all.
#[gpui::test]
fn an_empty_filter_says_what_is_empty(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let chip = cx
        .debug_bounds("cx-filter-Similar")
        .expect("the Similar chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-panel-empty-head").is_some(),
        "the empty Similar state stands (the note has a tension and a link)"
    );
    assert!(
        cx.debug_bounds("gx-group-similar").is_none(),
        "no Similar group"
    );
    let chip = cx
        .debug_bounds("cx-filter-Tensions")
        .expect("the Tensions chip");
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-group-tensions").is_some(),
        "the tension is still there under its chip"
    );
    assert!(
        cx.debug_bounds("gx-panel-empty-head").is_none(),
        "no empty state where the tension stands"
    );
}

/// One set of shown line types for both views (slice 5): a list chip is a ready-made set of the
/// Graph's row, a set made in the Graph that is none of the four leaves no list chip chosen, and
/// each view says in its status line that something is hidden, with one press to show all.
#[gpui::test]
fn the_list_and_the_graph_share_what_is_hidden(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{PanelFilter, scene::ALL_ON};
    let (ws, cx) = open_with_a_tension(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let press = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx.debug_bounds(id).expect(id);
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
    };
    let mask = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.gx.mask);
    assert!(
        cx.debug_bounds("gx-panel-hidden").is_none(),
        "nothing hidden: no line"
    );
    press(cx, "cx-filter-Tensions");
    assert!(cx.debug_bounds("gx-panel-hidden").is_some());

    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    assert_eq!(
        mask(cx),
        PanelFilter::Tensions.mask(),
        "the Graph shows the same set"
    );
    assert!(cx.debug_bounds("st-hidden").is_some() && cx.debug_bounds("st-all").is_some());
    // Links as well: a set that is none of the list's four
    press(cx, "gx-chip-1");
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        PanelFilter::of_mask(mask(cx)),
        None,
        "no list chip is chosen"
    );
    assert!(
        cx.debug_bounds("gx-link-entry-0").is_some()
            || cx.debug_bounds("gx-tension-row-0").is_some()
    );
    press(cx, "cx-show-all");
    assert_eq!(mask(cx), ALL_ON);
    assert!(cx.debug_bounds("gx-panel-hidden").is_none());

    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("st-hidden").is_none() && cx.debug_bounds("st-all").is_none());
    press(cx, "gx-chip-1");
    assert!(cx.debug_bounds("st-hidden").is_some());
    press(cx, "st-all");
    assert_eq!(mask(cx), ALL_ON, "one press in the Graph shows all too");
}

/// A landed result redraws the open panel with no input event (owner, 15 Dec
/// 2026): the similarity index lands in the graph while the panel stands (the
/// graph was visited, so an install relayouts — the path that once held its
/// redraw for the layout), and the Similar passages group appears in the next
/// plain frame — the frame the app draws only for views told they changed —
/// not after the next click.
#[gpui::test]
fn a_landed_result_redraws_the_open_panel(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_similar_note(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-tension-row-0").is_some(),
        "the tension stands"
    );
    assert!(
        cx.debug_bounds("gx-group-similar").is_none(),
        "no similarity index yet, so no similar topics"
    );
    index_the_similar_note(&ws, cx);
    plain_frame(cx);
    assert!(
        cx.debug_bounds("gx-group-similar").is_some(),
        "the landed similarity redraws the panel on its own, with no click"
    );
    assert!(
        cx.debug_bounds("gx-tension-row-0").is_some(),
        "the tension still stands after the redraw"
    );
}

/// Saying what Delu found keeps it on the card after the graph is built again: both
/// passages were saved with the find, and its question stands while the relation does.
#[gpui::test]
fn picking_a_find_keeps_its_question_after_a_reload(cx: &mut TestAppContext) {
    let (ws, cx) = open_panel_fixture(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let heavy = "Essays/Heavy boots.md";
    let card = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            w.gx_card_with(&me, heavy, cx).expect("the card")
        })
    };
    let before = card(&ws, cx);
    let asked = before.question().expect("Delu asks").as_str().to_owned();
    ws.update_in(cx, |w, window, cx| {
        w.gx_pick(&before, delu_graph::Pick::Disagrees, window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(64))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
    });
    for _ in 0..200 {
        plain_frame(cx);
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    draw(cx, &ws, (1440., 900.));
    let after = card(&ws, cx);
    assert_eq!(after.word(), delu_graph::CardWord::Disagrees);
    assert_eq!(after.marks_here().len(), 1, "the person's own mark");
    assert_eq!(
        after.question().map(|q| q.as_str()),
        Some(asked.as_str()),
        "Delu's question stands"
    );
}

/// The panel drags at its left edge and keeps the width; a double-click returns
/// it to the default (owner, 15 Dec 2026).
#[gpui::test]
fn the_panel_resizes_by_its_left_edge(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let panel = cx.debug_bounds("gx-panel").expect("the panel");
    assert!(
        (f32::from(panel.size.width) - 380.).abs() <= 1.,
        "the default width: {panel:?}"
    );
    let edge = point(panel.origin.x + px(2.), panel.origin.y + px(200.));
    cx.simulate_mouse_down(edge, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let aim = point(px(1440. - 460.), px(200.));
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let panel = cx.debug_bounds("gx-panel").expect("the panel");
    assert!(
        (f32::from(panel.size.width) - 460.).abs() <= 2.,
        "dragged wider: {panel:?}"
    );
    let saved = ws.read_with(cx, |w, _| w.store.settings().connections_width);
    assert!(
        saved.is_some_and(|v| (v - 460.).abs() <= 2.),
        "the dragged width is kept: {saved:?}"
    );
    let edge = point(panel.origin.x + px(2.), panel.origin.y + px(200.));
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: edge,
        modifiers: gpui::Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let panel = cx.debug_bounds("gx-panel").expect("the panel");
    assert!(
        (f32::from(panel.size.width) - 380.).abs() <= 1.,
        "double-click restored the default: {panel:?}"
    );
    let saved = ws.read_with(cx, |w, _| w.store.settings().connections_width);
    assert!(
        saved.is_some_and(|v| (v - 380.).abs() <= 1.),
        "the double-click reset is kept across restarts: {saved:?}"
    );
    cx.simulate_mouse_up(edge, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
}

/// No text leaves its card at any width from the panel minimum to its maximum
/// (owner, 15 Dec 2026: titles ran past the right edge at the default width).
/// The fixture carries every card kind — confirmed tension, both proposals,
/// an elsewhere similar passage, written links and linked-here lines — plus a
/// one-word note title longer than the minimum panel is wide, and Markdown in
/// the passages. The chips stay on one row at every width.
#[gpui::test]
fn panel_text_stays_inside_its_card_at_every_width(cx: &mut TestAppContext) {
    let ann = |event: &str, id: &str, exact: &str, start: usize, src: &str, quote: &str| {
        format!(
            r#"{{"type":"created","event_id":"{event}","at":1,"annotation":{{"id":"{id}","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{{"exact":"{exact}","prefix":"","suffix":"","start":{},"end":{}}},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{{"note_id":"{src}","block_id":"b1","quote":"{quote}"}}]}}}}"#,
            start,
            start + exact.len()
        )
    };
    let shared =
        "We bought the same heavy boots and walked the same muddy lane every morning for years.";
    let long_title = "Supercalifragilisticexpialidocious";
    let self_text = format!(
        "---\ndelu-id: 01QA48SELF\n---\n# Bus manifesto\n\nThe bus is ours and nobody should have to wait in the rain for it, not in February, not with the shopping, not ever, and the timetable is a promise the city makes to the poorest streets first. See [[Walking is great]].\n\n- **Our** bus, our streets\n- every morning\n\n{shared}\n"
    );
    let walk_text = "---\ndelu-id: 01QA48SRC\n---\n# Walking is great\n\nWalking beats any bus on a wet night. You see more, you never wait, and you arrive already awake with your face turned to the weather. Back to [[Bus manifesto]].\n\nI never wait for anything at a bus stop any more.\n".to_owned();
    let long_text = format!(
        "---\ndelu-id: 01QA48SRC2\n---\n# {long_title}\n\nA very long name for a short note about buses. See [[Bus manifesto]].\n\n> [!NOTE]\n> Mind the platform edge.\n\n{shared}\n"
    );
    let exact = "The bus is ours and nobody should have to wait in the rain for it, not in February, not with the shopping, not ever, and the timetable is a promise the city makes to the poorest streets first.";
    let start = self_text.find(exact).expect("the quote stands in its note");
    let ann1 = ann(
        "ev1",
        "01QA48CARD00000000000000001",
        exact,
        start,
        "01QA48SRC",
        "Walking beats any bus on a wet night. You see more, you never wait, and you arrive already awake with your face turned to the weather.",
    );
    let quote = |text: &str, exact: &str, note: &str| {
        let start = text.find(exact).expect("the quote stands in its note");
        serde_json::json!({
            "note": note, "block": 1,
            "anchor": {"exact": exact, "prefix": "", "suffix": "", "start": start, "end": start + exact.len()},
            "cut": false,
        })
    };
    let rel1 = serde_json::json!({
        "ev": "proposed", "eid": "evp1",
        "edge": delu_graph::EdgeId::derive(
            delu_graph::EdgeType::PullsAgainst,
            "Essays/Bus manifesto.md",
            "Essays/Supercalifragilisticexpialidocious.md",
            "",
        ).as_str(),
        "type": "pulls_against",
        "a": "Essays/Bus manifesto.md",
        "b": "Essays/Supercalifragilisticexpialidocious.md",
        "evidence": [
            quote(&self_text, "The bus is ours and nobody should have to wait in the rain for it", "Essays/Bus manifesto.md"),
            quote(&long_text, "A very long name for a short note about buses.", "Essays/Supercalifragilisticexpialidocious.md"),
        ],
        "by": "ai", "model": "mock",
        "reason": "The long-named note says buses are a chore best avoided.",
        "confidence": 8000,
        "basis": crate::delu_graph::build::passage_basis(
            delu_graph::content_hash("The bus is ours and nobody should have to wait in the rain for it"),
            delu_graph::content_hash("A very long name for a short note about buses.")),
        "at": 2,
    })
    .to_string();
    let files = [
        ("Essays/Bus manifesto".to_owned(), self_text),
        ("Essays/Walking is great".to_owned(), walk_text),
        (format!("Essays/{long_title}"), long_text),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{ann1}\n"),
        ),
        (
            ".delu/graph/relations.jsonl".to_owned(),
            format!("{rel1}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Bus manifesto")
            .map(|e| e.id.clone())
            .expect("the open note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    seed_hashing_embedder(&ws, cx);
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    for _ in 0..2000 {
        let indexed = ws.read_with(cx, |w, cx| {
            let me = w.reader.path.clone().expect("the open note");
            w.gx_connections(&me, cx)
                .iter()
                .any(|(t, hs)| *t == delu_graph::EdgeType::SimilarTo && !hs.is_empty())
        });
        if indexed {
            break;
        }
        draw(cx, &ws, (1440., 900.));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    let sels = [
        "gx-filter-chips",
        "cx-filter-All",
        "cx-filter-Tensions",
        "cx-filter-Similar",
        "cx-filter-Links",
        "gx-group-tensions",
        "gx-group-similar",
        "gx-card-line-Essays/Supercalifragilisticexpialidocious.md",
        "gx-card-title-Essays/Supercalifragilisticexpialidocious.md",
        "gx-tension-row-0",
        "gx-link-entry-0",
        "gx-panel-foot",
    ];
    let mut width = 300.;
    while width <= 560. {
        ws.update(cx, |w, cx| {
            w.connections_width = width;
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
        let panel = cx.debug_bounds("gx-panel").expect("the panel");
        assert!(
            (f32::from(panel.size.width) - width).abs() <= 1.5,
            "panel at {width}: {panel:?}"
        );
        let right = f32::from(panel.right());
        let left = f32::from(panel.origin.x);
        for sel in sels {
            if let Some(b) = cx.debug_bounds(sel) {
                assert!(
                    f32::from(b.right()) <= right + 1. && f32::from(b.origin.x) >= left - 1.,
                    "{sel} escapes the panel at width {width}: \
                     left {} right {} panel {left}..{right}",
                    f32::from(b.origin.x),
                    f32::from(b.right()),
                );
            }
        }
        let chips: Vec<_> = [
            "cx-filter-All",
            "cx-filter-Tensions",
            "cx-filter-Similar",
            "cx-filter-Links",
        ]
        .iter()
        .filter_map(|c| cx.debug_bounds(c))
        .collect();
        assert_eq!(chips.len(), 4, "four chips at width {width}");
        let y0 = f32::from(chips[0].origin.y);
        assert!(
            chips
                .iter()
                .all(|c| (f32::from(c.origin.y) - y0).abs() <= 1.),
            "the chips stay on one row at width {width}: {chips:?}"
        );
        width += 20.;
    }
    // The fixture really did put every card kind on screen at the maximum.
    for sel in [
        "gx-group-tensions",
        "gx-card-line-Essays/Supercalifragilisticexpialidocious.md",
        "gx-card-title-Essays/Supercalifragilisticexpialidocious.md",
        "gx-tension-row-0",
    ] {
        assert!(cx.debug_bounds(sel).is_some(), "All shows {sel}");
    }
}

/// Slice B: a tension's preview opens the side-by-side compare in the panel (wide
/// overlay on desktop, the note's measure untouched). Changing what it says is the
/// card's menu, not a button here.
#[gpui::test]
fn tension_compare_in_panel(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_tensions_and_a_similar(cx);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let measure = cx.debug_bounds("page-text").expect("the note's measure");
    let row = cx
        .debug_bounds("gx-tension-row-0")
        .expect("the first tension row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let compare = cx
        .debug_bounds("gx-preview-compare")
        .expect("the preview's Compare button");
    cx.simulate_click(compare.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-compare-card").is_some(),
        "the compare card stands in the panel"
    );
    assert!(
        cx.debug_bounds("gx-compare-side-this").is_some(),
        "this note's side of the compare"
    );
    assert!(
        cx.debug_bounds("gx-compare-side-other").is_some(),
        "the other note's side of the compare"
    );
    assert!(
        cx.debug_bounds("gx-panel-wide").is_some(),
        "the panel widened to the compare overlay"
    );
    let after = cx
        .debug_bounds("page-text")
        .expect("the note's measure under the overlay");
    assert!(
        (f32::from(after.right()) - f32::from(measure.right())).abs() <= 1.
            && (f32::from(after.origin.x) - f32::from(measure.origin.x)).abs() <= 1.,
        "the wide overlay did not shrink the note measure: {measure:?} -> {after:?}"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            w.gx.expanded.as_ref().is_some_and(|p| p.compare),
            "the compare layer is open over the preview"
        );
    });
    for gone in ["gx-compare-keep-both", "gx-compare-not-contradiction"] {
        assert!(
            cx.debug_bounds(gone).is_none(),
            "{gone}: the card's menu does that"
        );
    }
}

/// Slice E follow-up: a quoted passage cut at the cap is shown as an excerpt — marked
/// with an ellipsis where it is cut — while the quote itself stays verbatim, so Open
/// still selects exactly the quoted words (no ellipsis in the needle).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_cut_passage_quote_shows_an_ellipsis_but_opens_verbatim(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::{LiveHit, LiveQuery};
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};
    crate::delu_sync::prefs::set_meaning_for_test(Some(true));
    set_for_test(Some(MeaningSearch::Ready));
    let full = "Cities copy the same parking quota into every street and every suburb \
until the streets themselves repeat the same rule back to anyone who reads them \
closely enough to notice the pattern holding across the whole map and beyond it \
into the next valley where the same quota returns again unchanged by anything \
the valley does differently at all.";
    let cut_at = full[..240].rfind(' ').expect("a word boundary");
    let quote = full[..cut_at].to_owned();
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Essays/Parking".to_owned(),
                "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
            ),
            (
                "Essays/Newsletter".to_owned(),
                format!("# Newsletter\n\n{full}\n"),
            ),
        ],
    );
    // Settle the startup listing parsed, as the slice A navigation tests do: left
    // alone it can land back on the folder page after a later draw.
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays/Parking.md")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    let newsletter = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays/Newsletter.md")
            .map(|e| e.id.clone())
            .expect("Newsletter is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    let (note, other) = ws.read_with(cx, |w, _| {
        let note = w.reader.path.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .find(|e| e.meta.rel == "Essays/Newsletter.md")
            .map(|e| e.meta.rel.clone())
            .expect("a second note");
        (note, other)
    });
    ws.update(cx, |w, cx| {
        w.gx.live_for = Some(LiveQuery {
            note_rel: note.clone(),
            block: 0,
            hash: delu_graph::content_hash("Cities copy the same parking quota."),
            text: "Cities copy the same parking quota.".to_owned(),
            due_ms: 0,
            done: true,
            finished: false,
        });
        w.gx.live_hits = vec![LiveHit {
            key: delu_graph::NoteKey::new(&other).expect("a note key"),
            block: 1,
            bytes: 0..10,
            score: 0.9,
            quote: quote.clone(),
            hit_text: full.to_owned(),
            query_note: delu_graph::NoteKey::new(&note).expect("a note key"),
            query_hash: delu_graph::content_hash("Cities copy the same parking quota."),
            cut: true,
        }];
        cx.notify();
        w.sync.embed = crate::delu_sync::EmbedPhase::Ready;
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "the cut passage card shows at 1440"
    );
    assert_inside(cx, "gx-panel", "gx-live-hit-0");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "the cut passage card shows at 390"
    );
    draw(cx, &ws, (1440., 900.));
    let open_sel = format!("gx-live-open-{other}-1");
    assert!(
        bounds_of(cx, &open_sel).is_none(),
        "actions stay hidden until the card is picked"
    );
    let row = cx
        .debug_bounds("gx-live-hit-0")
        .expect("the hit card picks in place");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let open = bounds_of(cx, &open_sel).expect("the picked card's Open button");
    cx.simulate_click(open.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.current.as_deref(), Some(newsletter.as_str()));
        let ed = w.editor.clone().expect("the opened note's editor");
        let e = ed.read(cx);
        let (a, h) = (e.core.sel.anchor, e.core.sel.head);
        let text = e
            .core
            .text_of(a.block)
            .map(|t| t.text.clone())
            .expect("the block's text");
        assert_eq!(
            text.get(a.offset..h.offset).unwrap_or(""),
            quote,
            "Open selects the verbatim quote: the ellipsis is display only"
        );
    });
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

// ---- close-zoom excerpts (graph-zoom slice 1) ----

fn excerpt_files(first_line: &str) -> Vec<(String, String)> {
    (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\n{first_line} for note {i}. See [[Note {}]].\n",
                    (i + 1) % 8
                ),
            )
        })
        .collect()
}

fn painted_excerpts(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let canvas = ws.read_with(cx, |w, _| w.gx.canvas.clone());
    match canvas {
        Some(c) => c.read_with(cx, |c, _| c.painted_excerpts()),
        None => Vec::new(),
    }
}

/// Centres the camera on `rel` at `zoom` (a direct set, as the canvas's own zoom leaves it).
fn zoom_graph_on(ws: &Entity<Workspace>, cx: &mut VisualTestContext, rel: &str, zoom: f32) {
    use crate::delu_graph::ui::scene::Camera;
    // A layout that just landed springs its notes into place on the wall clock, and the camera is
    // aimed at where they end up. Aim once they are there: otherwise what sits under the zoom
    // focus (and so which idea the card latches) depends on how busy the machine is.
    let settling = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.gx.scene.as_ref().is_some_and(|s| s.settling()))
    };
    for _ in 0..1000 {
        if !settling(cx) {
            break;
        }
        crate::clock::advance(std::time::Duration::from_millis(16));
    }
    assert!(!settling(cx), "the notes came to rest");
    ws.update(cx, |w, cx| {
        let scene = w.gx.scene.clone().expect("a scene");
        let ix = scene.by_path.get(rel).copied().expect("the note is drawn");
        let p = scene.nodes[ix as usize].p;
        w.gx.selected = Some(rel.to_owned());
        w.gx.touched.set(true);
        w.gx.cam.set(Some(Camera {
            x: p[0],
            y: p[1],
            zoom,
        }));
        cx.notify();
    });
}

/// Draws until an excerpt line containing `needle` is painted (the read is background).
fn poll_excerpt(ws: &Entity<Workspace>, cx: &mut VisualTestContext, needle: &str) -> Vec<String> {
    for _ in 0..200 {
        draw(cx, ws, (1440., 900.));
        cx.run_until_parked();
        let shown = painted_excerpts(ws, cx);
        if shown.iter().any(|l| l.contains(needle)) {
            return shown;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    painted_excerpts(ws, cx)
}

fn painted_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let canvas = ws.read_with(cx, |w, _| w.gx.canvas.clone());
    match canvas {
        Some(c) => c.read_with(cx, |c, _| c.painted_card()),
        None => false,
    }
}

/// Draws until the zoom card's text is painted (its read is background).
fn poll_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    for _ in 0..200 {
        draw(cx, ws, (1440., 900.));
        cx.run_until_parked();
        if painted_card(ws, cx) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    painted_card(ws, cx)
}

#[gpui::test]
fn zooming_in_opens_the_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Cardigan harbour lights"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Note 0.md", 8.);
    assert!(poll_card(&ws, cx), "the card's text paints at card zoom");
    let (card_node, want) = ws.read_with(cx, |w, _| {
        let node =
            w.gx.frame
                .borrow()
                .as_ref()
                .and_then(|f| f.card.clone())
                .map(|c| c.node);
        let want =
            w.gx.scene
                .as_ref()
                .and_then(|s| s.by_path.get("Note 0.md").copied());
        (node, want)
    });
    assert_eq!(card_node, want, "the card belongs to the zoomed note");
    zoom_graph_on(&ws, cx, "Note 0.md", 5.);
    assert!(
        poll_card(&ws, cx),
        "the card's text paints under the veil mid-morph"
    );
    zoom_graph_on(&ws, cx, "Note 0.md", 1.);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(!painted_card(&ws, cx), "zooming back out drops the card");
    let gone = ws.read_with(cx, |w, _| {
        w.gx.frame.borrow().as_ref().and_then(|f| f.card.clone())
    });
    assert!(gone.is_none(), "no card under PAGE_ZOOM");
}
/// S7-1 (review round 4): a card aimed at an idea disc opens at the idea's passage
/// (title folded away), not at the note's title lines.
#[gpui::test]
fn a_zoom_card_on_an_idea_opens_at_its_passage(cx: &mut TestAppContext) {
    let files = vec![
        (
            "Harbour".to_owned(),
            "# Harbour lights\n\nThe ferry leaves at dawn before the harbour wakes. Gulls circle the mast.\n\nSee [[Gulls]].\n".to_owned(),
        ),
        (
            "Gulls".to_owned(),
            "# Gulls\n\nGulls circle the mast above the ferry at dawn.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Harbour.md", 6.);
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    let (at, canvas) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let f = f.as_ref().expect("a frame");
        let scene = w.gx.scene.as_ref().expect("scene");
        let note_ix = scene.by_path["Harbour.md"];
        let disc = f
            .ideas
            .iter()
            .find(|i| i.note == note_ix)
            .expect("an idea disc is drawn");
        (disc.p, w.gx.canvas.clone().expect("the canvas"))
    });
    canvas.update(cx, |c, _| c.set_zoom_focus_for_test(at));
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    assert!(poll_card(&ws, cx), "the card's text paints");
    let canvas = ws.read_with(cx, |w, _| w.gx.canvas.clone().expect("the canvas"));
    let first = canvas
        .read_with(cx, |c, _| c.painted_card_first_line())
        .expect("a shaped first line");
    assert!(
        first.starts_with("The ferry leaves at dawn"),
        "the card opens at the idea passage, not the title: {first:?}"
    );
}

/// S7-3 (review round 4): a landing on an idea selects exactly its (source) range
/// in the editor — markup included — and Back restores the pre-zoom camera with
/// the idea still selected.
#[gpui::test]
fn landing_on_an_idea_selects_its_range_and_back_restores_it(cx: &mut TestAppContext) {
    let para = "**The ferry leaves at dawn** before the harbour wakes. Gulls circle the mast.";
    let files = vec![
        (
            "Harbour".to_owned(),
            format!("# Harbour lights\n\n{para}\n\nSee [[Gulls]].\n"),
        ),
        (
            "Gulls".to_owned(),
            "# Gulls\n\nGulls circle the mast above the ferry at dawn.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Harbour.md", 6.);
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    let (at, canvas, want_id) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let f = f.as_ref().expect("a frame");
        let scene = w.gx.scene.as_ref().expect("scene");
        let note_ix = scene.by_path["Harbour.md"];
        let disc = f
            .ideas
            .iter()
            .find(|i| i.note == note_ix)
            .expect("an idea disc is drawn");
        (
            disc.p,
            w.gx.canvas.clone().expect("the canvas"),
            disc.id.clone(),
        )
    });
    canvas.update(cx, |c, _| c.set_zoom_focus_for_test(at));
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    zoom_graph_on(&ws, cx, "Harbour.md", 12.);
    let mut landed = false;
    for _ in 0..100 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.view) == View::Doc {
            landed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(landed, "landing on the idea opens the note");
    let (anchor, head) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the editor").read(cx);
        (
            (e.core.sel.anchor.block, e.core.sel.anchor.offset),
            (e.core.sel.head.block, e.core.sel.head.offset),
        )
    });
    assert_eq!(anchor.0, head.0, "selection stays in the idea's one block");
    assert_eq!(
        anchor.1, 0,
        "selection starts at the idea's first character"
    );
    assert_eq!(
        head.1,
        delu_graph::plain_text(para).chars().count(),
        "the whole idea range is selected (source needle, markup included)"
    );
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    let mut reversed = false;
    for _ in 0..200 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if matches!(ws.read_with(cx, |w, _| w.gx.cam.get()), Some(c) if c.zoom < 4.) {
            reversed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(reversed, "Back reversed out under PAGE_ZOOM");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Graph);
        assert_eq!(w.gx.selected.as_deref(), Some("Harbour.md"));
        assert_eq!(
            w.gx.idea_selected,
            Some(want_id),
            "the landed idea is still selected on return"
        );
    });
}

/// S7-3: with Motion Off the landing still selects the idea range (the cut
/// replaces the morph, never the selection).
#[gpui::test]
fn landing_on_an_idea_with_motion_off_still_selects(cx: &mut TestAppContext) {
    let para = "**The ferry leaves at dawn** before the harbour wakes. Gulls circle the mast.";
    let files = vec![
        (
            "Harbour".to_owned(),
            format!("# Harbour lights\n\n{para}\n\nSee [[Gulls]].\n"),
        ),
        (
            "Gulls".to_owned(),
            "# Gulls\n\nGulls circle the mast above the ferry at dawn.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // Restore even if an assert below panics: the flag is thread-global and the
    // harness may reuse this thread for the paper tests (review round 6).
    struct CameraOffGuard;
    impl Drop for CameraOffGuard {
        fn drop(&mut self) {
            crate::delu_graph::ui::canvas::force_camera_off(false);
        }
    }
    let _camera_off_guard = CameraOffGuard;
    crate::delu_graph::ui::canvas::force_camera_off(true);
    zoom_graph_on(&ws, cx, "Harbour.md", 6.);
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    let (at, canvas) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let f = f.as_ref().expect("a frame");
        let disc = f.ideas.first().expect("an idea disc is drawn");
        (disc.p, w.gx.canvas.clone().expect("the canvas"))
    });
    canvas.update(cx, |c, _| c.set_zoom_focus_for_test(at));
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    zoom_graph_on(&ws, cx, "Harbour.md", 12.);
    let mut landed = false;
    for _ in 0..100 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.view) == View::Doc {
            landed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    crate::delu_graph::ui::canvas::force_camera_off(false);
    assert!(landed, "the cut landing opens the note");
    let (anchor, head) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the editor").read(cx);
        (
            (e.core.sel.anchor.block, e.core.sel.anchor.offset),
            (e.core.sel.head.block, e.core.sel.head.offset),
        )
    });
    assert_eq!(anchor.0, head.0, "selection stays in the idea's one block");
    assert_eq!(anchor.1, 0, "selection starts at the idea");
    assert_eq!(
        head.1,
        delu_graph::plain_text(para).chars().count(),
        "the whole idea range is selected with Motion Off too"
    );
}

#[gpui::test]
fn zooming_to_landing_opens_the_note_and_back_reverses(cx: &mut TestAppContext) {
    let long = |name: &str, other: &str| {
        (
            name.to_owned(),
            format!(
                "# {name}\n\n{}\n\nSee [[{other}]].\n",
                (0..60)
                    .map(|i| format!("Paragraph {i} of {name} with enough words to scroll."))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            ),
        )
    };
    let (ws, cx) = open_files(cx, &[long("Note 0", "Note 1"), long("Note 1", "Note 0")]);
    // Put the editor away from the top first: landing must show the first
    // screen the card drew, not where the note was left. (No draw here:
    // opening the Graph right after a Doc draw at this size leaves the
    // canvas unpainted in the harness; the captured position below is set
    // by the pending restore the landing must override.)
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.restore_top = Some((10, 0.));
                cx.notify();
            });
        }
    });
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    for _ in 0..50 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| {
            w.gx.scene
                .as_ref()
                .is_some_and(|s| s.by_path.contains_key("Note 0.md"))
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    zoom_graph_on(&ws, cx, "Note 0.md", 12.);
    let mut landed = false;
    for _ in 0..50 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.view) == View::Doc {
            landed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(landed, "landing opens the note on the normal page");
    let (view, cur_path) = ws.read_with(cx, |w, _| {
        let path = w
            .current
            .as_ref()
            .and_then(|id| w.entries.iter().find(|e| e.id == *id))
            .map(|e| e.meta.rel.clone());
        (w.view, path)
    });
    assert_eq!(view, View::Doc, "landing opens the note on the normal page");
    assert_eq!(cur_path.as_deref(), Some("Note 0.md"));
    assert!(
        ws.read_with(cx, |w, _| w.gx.zoom_landed.is_some()),
        "the landing is remembered for the reverse leaving"
    );
    let (top, caret_at_start) = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().map_or((None, false), |e| {
            let e = e.read(cx);
            let first = e.core.doc.blocks.first().map(|b| b.id);
            (
                e.scroll_top(),
                first == Some(e.core.sel.head.block) && e.core.sel.head.offset == 0,
            )
        })
    });
    assert_eq!(top, None, "landing shows the first screen, at the top");
    assert!(
        caret_at_start,
        "the caret is at the start of the first block"
    );
    let mut focused = false;
    for _ in 0..50 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if editor_focused(&ws, cx) {
            focused = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(focused, "desktop landing keeps the normal open focus");
    // Back plays the growth in reverse to the pre-zoom camera.
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    let mut reversed = false;
    for _ in 0..200 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if matches!(ws.read_with(cx, |w, _| w.gx.cam.get()), Some(c) if c.zoom < 4.) {
            reversed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(reversed, "the reverse played back out under PAGE_ZOOM");
    let (view, sel) = ws.read_with(cx, |w, _| (w.view, w.gx.selected.clone()));
    assert_eq!(view, View::Graph);
    assert_eq!(
        sel.as_deref(),
        Some("Note 0.md"),
        "the landed note is selected on return"
    );
}

/// Slice 4 acceptance, phone side: a note landed from the Graph at phone
/// width carries the same top bar and dock as one opened from the library
/// (the parity test `the_phone_note_chrome_leads_back_to_the_library` pins
/// for the library path), and its drawer button opens the library.
#[gpui::test]
fn a_note_landed_from_the_graph_on_the_phone_keeps_the_library_chrome(cx: &mut TestAppContext) {
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nSee [[A]].\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    zoom_graph_on(&ws, cx, "A.md", 12.);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (view, cur_path) = ws.read_with(cx, |w, _| {
        let path = w
            .current
            .as_ref()
            .and_then(|id| w.entries.iter().find(|e| e.id == *id))
            .map(|e| e.meta.rel.clone());
        (w.view, path)
    });
    assert_eq!(view, View::Doc, "landing opens the note on the phone");
    assert_eq!(cur_path.as_deref(), Some("A.md"));
    assert!(
        !editor_focused(&ws, cx),
        "landing does not focus the editor on the phone (no keyboard for a reading gesture)"
    );
    for name in [
        "sidebar-toggle",
        "phone-back",
        "phone-conn",
        "doc-more",
        "bb-search",
        "bb-notes",
        "bb-check",
    ] {
        assert!(
            cx.debug_bounds(name).is_some(),
            "{name} drawn on the landed phone note"
        );
    }
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the drawer button");
    let at = point(
        toggle.origin.x + toggle.size.width / 2.,
        toggle.origin.y + toggle.size.height / 2.,
    );
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer button opens the library from the landed note"
    );
}

/// Slice 5: on the phone the touch pinch itself carries the zoom into the
/// card and landing (two fingers spreading,GPUI's Android route to the same
/// PinchEvent the trackpad uses). Repeated pinch cycles compound until the
/// landing zoom.
#[gpui::test]
fn a_touch_pinch_on_the_phone_lands_on_a_note(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase};
    let (ws, cx) = open_files(cx, &excerpt_files("Pinch harbour lights"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    let touch = |id: u64, phase: TouchPhase, x: f32| TouchEvent {
        id: TouchId(id),
        phase,
        position: point(px(x), px(420.)),
        predicted_position: None,
        force: None,
    };
    let mut landed = false;
    for _ in 0..4 {
        cx.simulate_event(touch(1, TouchPhase::Started, 175.));
        cx.simulate_event(touch(2, TouchPhase::Started, 215.));
        cx.simulate_event(touch(1, TouchPhase::Moved, 95.));
        cx.simulate_event(touch(2, TouchPhase::Moved, 295.));
        cx.simulate_event(touch(1, TouchPhase::Moved, 35.));
        cx.simulate_event(touch(2, TouchPhase::Moved, 355.));
        cx.simulate_event(touch(1, TouchPhase::Ended, 35.));
        cx.simulate_event(touch(2, TouchPhase::Ended, 355.));
        cx.run_until_parked();
        for _ in 0..10 {
            draw(cx, &ws, (390., 844.));
            if ws.read_with(cx, |w, _| w.view) == View::Doc {
                landed = true;
                break;
            }
        }
        if landed {
            break;
        }
    }
    assert!(landed, "the touch pinch landed on a note");
    assert!(
        ws.read_with(cx, |w, _| w.current.is_some()),
        "a note is open after the pinch landing"
    );
}

/// Slice 5: the phone Back chevron (merged main's phone-topbar work) leaves
/// a landed note the same way Back does: the growth reverses to the
/// pre-zoom camera with the landed note selected.
#[gpui::test]
fn the_phone_back_chevron_reverses_a_landed_note(cx: &mut TestAppContext) {
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nSee [[A]].\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    zoom_graph_on(&ws, cx, "A.md", 12.);
    for _ in 0..50 {
        draw(cx, &ws, (390., 844.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.view) == View::Doc {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc, "landed");
    let back = cx
        .debug_bounds("phone-back")
        .expect("the phone Back chevron on the landed note");
    let at = point(
        back.origin.x + back.size.width / 2.,
        back.origin.y + back.size.height / 2.,
    );
    cx.simulate_click(at, gpui::Modifiers::none());
    let mut reversed = false;
    for _ in 0..200 {
        draw(cx, &ws, (390., 844.));
        cx.run_until_parked();
        if matches!(ws.read_with(cx, |w, _| w.gx.cam.get()), Some(c) if c.zoom < 4.) {
            reversed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(reversed, "the chevron reversed the growth under PAGE_ZOOM");
    let (view, sel) = ws.read_with(cx, |w, _| (w.view, w.gx.selected.clone()));
    assert_eq!(view, View::Graph);
    assert_eq!(sel.as_deref(), Some("A.md"), "the landed note is selected");
}

/// Slice 5 acceptance, Motion Off: leaving a landed note cuts at once to
/// the pre-zoom camera instead of playing the reverse.
#[gpui::test]
fn motion_off_cuts_back_from_a_landed_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Still harbour lights"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    crate::design::motion::set_level(crate::design::motion::Level::Off);
    zoom_graph_on(&ws, cx, "Note 0.md", 12.);
    for _ in 0..50 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.view) == View::Doc {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc, "landed");
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let (view, zoom) = ws.read_with(cx, |w, _| (w.view, w.gx.cam.get().map(|c| c.zoom)));
    assert_eq!(view, View::Graph);
    assert!(
        matches!(zoom, Some(z) if z < 4.),
        "Motion Off cut straight to the pre-zoom camera: {zoom:?}"
    );
}

#[gpui::test]
fn zooming_in_shows_two_lines_under_a_label(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Quarrylights shine"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Note 0.md", 1.);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        painted_excerpts(&ws, cx).is_empty(),
        "no excerpts under the close zoom"
    );
    zoom_graph_on(&ws, cx, "Note 0.md", 2.2);
    let shown = poll_excerpt(&ws, cx, "Quarrylights shine for note 0");
    assert!(
        shown
            .iter()
            .any(|l| l.contains("Quarrylights shine for note 0")),
        "the selected note's first line under its label: {shown:?}"
    );
    assert!(shown.len() >= 2, "excerpt lines are drawn: {shown:?}");
}

#[gpui::test]
fn an_excerpt_follows_a_saved_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Amberharbours glow"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    // Note 1 is not the open note, so its excerpt comes from its file.
    zoom_graph_on(&ws, cx, "Note 1.md", 2.2);
    let shown = poll_excerpt(&ws, cx, "Amberharbours glow for note 1");
    assert!(
        shown.iter().any(|l| l.contains("Amberharbours")),
        "{shown:?}"
    );
    let root = ws.read_with(cx, |w, cx| {
        w.graph.read(cx).library().expect("a library").to_path_buf()
    });
    std::fs::write(
        root.join("Note 1.md"),
        "# Note 1\n\nZebra crossings stripe the avenue. See [[Note 2]].\n",
    )
    .expect("rewrite the note");
    ws.update(cx, |w, cx| {
        w.graph
            .update(cx, |g, cx| g.note_saved("Note 1.md".into(), cx))
    });
    let shown = poll_excerpt(&ws, cx, "Zebra crossings stripe");
    assert!(
        shown.iter().any(|l| l.contains("Zebra crossings stripe")),
        "the excerpt is re-read after the save: {shown:?}"
    );
    assert!(
        !shown
            .iter()
            .any(|l| l.contains("Amberharbours glow for note 1")),
        "the stale excerpt is gone: {shown:?}"
    );
}

#[gpui::test]
fn motion_off_shows_the_excerpt_with_no_fade(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Quarrylights shine"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    // After `open_files`: opening a library resets the thread's motion switches.
    crate::design::motion::set_level(crate::design::motion::Level::Off);
    zoom_graph_on(&ws, cx, "Note 0.md", 2.2);
    let shown = poll_excerpt(&ws, cx, "Quarrylights shine for note 0");
    let alphas: Vec<f32> = ws.read_with(cx, |w, _| {
        let frame = w.gx.frame.borrow();
        frame
            .as_ref()
            .map(|f| {
                f.labels
                    .iter()
                    .filter(|l| l.style == crate::delu_graph::ui::scene::LabelStyle::Excerpt)
                    .map(|l| l.alpha)
                    .collect()
            })
            .unwrap_or_default()
    });
    crate::design::motion::set_level(crate::design::motion::Level::Playful);
    assert!(
        shown
            .iter()
            .any(|l| l.contains("Quarrylights shine for note 0")),
        "{shown:?}"
    );
    assert!(
        !alphas.is_empty() && alphas.iter().all(|a| *a == 1.),
        "Off: no fade, excerpts at full alpha: {alphas:?}"
    );
}

#[gpui::test]
fn the_excerpt_switch_turns_them_off(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Quarrylights shine"));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.excerpts = false, cx);
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Note 0.md", 2.2);
    for _ in 0..10 {
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
    }
    assert!(
        painted_excerpts(&ws, cx).is_empty(),
        "the switch off draws no excerpt lines"
    );
}

#[gpui::test]
fn excerpt_text_is_not_written_to_the_graph_folder(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &excerpt_files("Quarrylights shine"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    zoom_graph_on(&ws, cx, "Note 0.md", 2.2);
    let shown = poll_excerpt(&ws, cx, "Quarrylights shine");
    assert!(
        shown.iter().any(|l| l.contains("Quarrylights")),
        "{shown:?}"
    );
    let root = ws.read_with(cx, |w, cx| {
        w.graph.read(cx).library().expect("a library").to_path_buf()
    });
    fn walk(
        dir: &std::path::Path,
        needle: &str,
        hits: &mut Vec<std::path::PathBuf>,
        walked: &mut usize,
    ) {
        // A missing folder or an unreadable file fails here (A16-03): a walk that
        // silently reached nothing would pass with the excerpt unchecked.
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("the graph folder {} is walked: {e}", dir.display()));
        for e in entries {
            let p = e.expect("a directory entry").path();
            if p.is_dir() {
                walk(&p, needle, hits, walked);
            } else {
                *walked += 1;
                let bytes =
                    std::fs::read(&p).unwrap_or_else(|e| panic!("{} is read: {e}", p.display()));
                if String::from_utf8_lossy(&bytes).contains(needle) {
                    hits.push(p);
                }
            }
        }
    }
    let mut hits = Vec::new();
    let mut walked = 0usize;
    // A fresh library with no relations or annotations has no
    // `.delu/graph` yet (places are only tracked for involved notes,
    // and this branch keys annotation-less notes id-less rather than
    // by path): walk the whole `.delu` then — the excerpt must not be
    // persisted anywhere in the library either way.
    let graph_dir = root.join(".delu/graph");
    let walk_root = if graph_dir.is_dir() {
        graph_dir
    } else {
        root.join(".delu")
    };
    walk(&walk_root, "Quarrylights", &mut hits, &mut walked);
    assert!(walked > 0, "the walk read files under .delu");
    assert!(
        hits.is_empty(),
        "excerpt text on disk under .delu: {hits:?}"
    );
}
/// Title travels slice 3: Open from the Graph seeds from the note's label on
/// the canvas, as last painted.
#[gpui::test]
fn a_graph_open_carries_the_title(cx: &mut TestAppContext) {
    use super::title_travel::{playful, title_glyphs, travelling, unfreeze};
    let files: Vec<(String, String)> = (0..6)
        .map(|i| {
            (
                format!("Note {i}"),
                format!("# Note {i}\n\nSee [[Note {}]].\n", (i + 1) % 6),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let here = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("a note is open");
    // Select the other note first: the declutter paints the selected note's
    // label (and drops most others), so its label is there to seed from.
    let (other, rel, key) = ws.read_with(cx, |w, _| {
        let e = w
            .entries
            .iter()
            .find(|e| e.id != here)
            .expect("another note");
        let key = w.gx.scene.as_ref().and_then(|s| {
            s.nodes
                .iter()
                .find(|n| n.key.as_str() == e.meta.rel || n.key.as_str().contains(&e.title))
                .map(|n| n.key.as_str().to_owned())
        });
        (e.id.clone(), e.meta.rel.clone(), key)
    });
    let key = key.expect("a node for the other note");
    ws.update(cx, |w, cx| {
        w.gx.selected = Some(key);
        w.gx.picked = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    playful(cx);
    ws.update_in(cx, |w, window, cx| w.gx_open_note(&rel, window, cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(other.clone()),
        "the graph open landed"
    );
    assert_eq!(
        travelling(&ws, cx),
        Some(other),
        "the travel runs from the canvas label"
    );
    assert!(
        title_glyphs(&ws, cx).is_empty(),
        "the editor hides the travelling title at t=0"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    assert!(
        title_glyphs(&ws, cx).len() >= 4,
        "at 240 ms the editor paints its own title"
    );
    draw(cx, &ws, (1440., 900.));
    assert_eq!(travelling(&ws, cx), None, "the travel ended at landing");
    unfreeze();
}

/// Tab until the ring is round `id`: the control is in the tab order.
pub(super) fn tab_to(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: &'static str) {
    for _ in 0..200 {
        cx.simulate_keystrokes("tab");
        draw(cx, ws, (1440., 900.));
        let control = cx.debug_bounds(id).expect("drawn");
        if cx
            .debug_bounds("focus-ring")
            .is_some_and(|ring| ring.center() == control.center())
        {
            return;
        }
    }
    panic!("Tab never reached {id}");
}

/// A focused control is clicked on the key's release, which the test keyboard doesn't send.
pub(super) fn activate(cx: &mut VisualTestContext, ws: &Entity<Workspace>, key: &'static str) {
    cx.simulate_keystrokes(key);
    let keystroke = gpui::Keystroke::parse(key).expect("parses");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
    draw(cx, ws, (1440., 900.));
}

/// H3: the keyboard opens the Graph's menu and gets its button back when the menu closes.
#[gpui::test]
fn the_keyboard_opens_the_graph_menu_and_returns(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    // A screen reader is connected before the Graph opens.
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    // The Graph's bar is a cached view: only a full redraw lists its nodes.
    let tree = cx
        .update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json()
        })
        .expect("the accessibility tree");
    assert!(tree.contains("Graph options"), "the dots have a name");
    tab_to(cx, &ws, "gx-more");
    activate(cx, &ws, "enter");
    assert!(cx.debug_bounds("gx-more-count").is_some(), "Enter opens it");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gx-more-count").is_none(), "Esc shuts it");
    assert!(ws.read_with(cx, |w, _| w.view == View::Graph), "only it");
    let button = cx.debug_bounds("gx-more").expect("drawn");
    assert_eq!(
        cx.debug_bounds("focus-ring").map(|r| r.center()),
        Some(button.center()),
        "the focus is back on the button"
    );
}

/// H3: "Check the whole library" is reached and pressed by keyboard.
#[gpui::test]
fn the_keyboard_presses_check_the_whole_library(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let (ws, cx) = open_with_pairs(cx);
    super::ai_page::connect(&ws, cx);
    ws.update(cx, |w, cx| {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> =
            std::sync::Arc::new(delu_ai::MockLlm::new());
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        // Held for the person's consent, so the press asks for it: the proof it arrived.
        w.graph_push_llm(
            crate::delu_graph::LlmHandle {
                key_hold: crate::key_state::KeyHold::default(),
                client: delu_reader::SharedLlm::new(client),
                model: delu_ai::ModelRef {
                    provider: delu_ai::ProviderKind::Anthropic,
                    model: "mock".into(),
                },
                test_double: true,
                refusal: None,
                disclosure_held: true,
            },
            cx,
        );
        w.gx_open(Mode::Tensions, cx);
    });
    draw(cx, &ws, (1440., 900.));
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    let graph = ws.read_with(cx, |w, _| w.graph.clone());
    let _sub = cx.update(|_, app| {
        app.subscribe(
            &graph,
            move |_, event: &crate::delu_graph::model::GraphEvent, _| {
                if matches!(event, crate::delu_graph::model::GraphEvent::Consent(_)) {
                    seen.set(true);
                }
            },
        )
    });
    tab_to(cx, &ws, "gx-pass");
    assert!(!asked.get(), "Tab alone sends nothing");
    activate(cx, &ws, "enter");
    assert!(asked.get(), "Enter presses it");
}

/// Four alike notes on the Graph, with the device's similar notes read: four pairs with a
/// "Similar topic" card (three by the whole notes, one by a paragraph of each) that could be
/// compared.
fn open_with_pairs(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let files: Vec<(String, String)> = (0..4)
        .map(|i| {
            let more = ["downtown", "near schools", "by stations", "on arterials"][i];
            (
                format!("Parking {i}"),
                format!(
                    "# Parking {i}\n\nCities copy the same parking quota from each other, and \
                     nobody checks whether the quota fits the street {more}.\n"
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| {
            g.set_embedder(
                Some((
                    std::sync::Arc::new(delu_embed::HashingEmbedder::new(64))
                        as std::sync::Arc<dyn delu_embed::Embedder>,
                    "test-hashing".to_owned(),
                )),
                true,
                cx,
            );
        });
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    for _ in 0..1000 {
        draw(cx, &ws, (1440., 900.));
        if ws.read_with(cx, |w, cx| w.graph.read(cx).similar_ready()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    (ws, cx)
}

/// Rest 13: the line by "Check the whole library" counts pairs, not the calls that carry them.
#[gpui::test]
fn the_library_check_counts_pairs(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_pairs(cx);
    let (pairs, _) = ws.read_with(cx, |w, cx| w.graph.read(cx).library_estimate());
    assert_eq!(pairs, 4, "four pairs, which one call carries");
}

/// A note the writer links to that the device also finds alike: one "Linked" card under
/// Links, counted once, and not listed again near the paragraph.
#[gpui::test]
fn a_linked_note_that_is_also_similar_is_one_linked_card(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::note_cards::Group;
    let (ws, cx) = open_with_a_similar_note_and(cx, "\nSee [[Lots]].\n");
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    index_the_similar_note(&ws, cx);
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let me = w.reader.path.clone().expect("the open note");
        let lots: Vec<_> = w
            .gx_listed(&me, cx)
            .into_iter()
            .filter(|(_, c)| c.other().as_str() == "Lots.md")
            .map(|(g, c)| (g, c.word()))
            .collect();
        assert_eq!(lots, [(Group::Links, delu_graph::CardWord::Linked)]);
        assert!(
            w.gx_near_hits(&me, cx)
                .iter()
                .all(|h| h.key.as_str() != "Lots.md"),
            "not listed twice"
        );
    });
    assert!(cx.debug_bounds("gx-group-similar").is_none());
}

/// Two linked notes with the first one open and its graph read, the keys on the window.
fn linked_pair(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]] for the rest.\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nWeekly, on Fridays.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the note is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw_until_graph_built(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let f = ws.read(cx).focus.clone();
        window.focus(&f, cx);
    });
    draw(cx, &ws, (1440., 900.));
    (ws, cx)
}

fn keys_in_panel(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        ws.read(cx)
            .gx
            .panel_focus
            .as_ref()
            .is_some_and(|h| h.contains_focused(window, cx))
    })
}

/// Tab reaches the open Connections panel, past the note's editor, which keeps Tab for itself:
/// its buttons, chips and cards ring, Enter does what a click does, and Esc leaves the keys on
/// the note.
#[gpui::test]
fn tab_reaches_the_connections_panel_and_esc_returns_to_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = linked_pair(cx);
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    draw(cx, &ws, (1440., 900.));
    for id in [
        "cx-show-in-graph",
        "cx-filter-All",
        "cx-filter-Links",
        "gx-card-line-Newsletter.md",
        "gx-card-title-Newsletter.md",
        "gx-card-body-Newsletter.md",
    ] {
        tab_to(cx, &ws, id);
        assert!(keys_in_panel(&ws, cx), "{id} is in the panel");
    }
    activate(cx, &ws, "enter");
    assert!(
        ws.read_with(cx, |w, _| w.gx.expanded.is_some()),
        "Enter previews the card, once"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections && w.gx.expanded.is_none()),
        "the preview goes first"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| !w.gx.note_connections));
    assert!(editor_focused(&ws, cx), "the keys are back on the note");
}

/// Opened from the keyboard (its button, or the command palette) the panel takes the keys, and F6
/// goes to it from the note. ⌘⇧C is Copy as Markdown's alone.
#[gpui::test]
fn the_panel_opened_by_keyboard_takes_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = linked_pair(cx);
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("cmd-shift-c");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.gx.note_connections),
        "no key of its own"
    );
    tab_to(cx, &ws, "tb-conn");
    activate(cx, &ws, "enter");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(keys_in_panel(&ws, cx));
    assert!(cx.debug_bounds("focus-ring").is_some(), "with its ring");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(editor_focused(&ws, cx));
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        !keys_in_panel(&ws, cx),
        "a pointer leaves the keys where they are"
    );
    cx.simulate_keystrokes("f6");
    draw(cx, &ws, (1440., 900.));
    assert!(keys_in_panel(&ws, cx), "F6 from the note");
}

/// Which of `ids` Tab (or ⇧Tab) lands on, in the order it takes them, over one round of the window
/// from the workspace's own handle. The Find field shows the caret in place of a ring.
fn tab_round(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    at: (f32, f32),
    key: &'static str,
    ids: &[&'static str],
) -> Vec<&'static str> {
    cx.update(|window, cx| {
        let root = ws.read(cx).focus.clone();
        window.focus(&root, cx);
    });
    draw(cx, ws, at);
    let mut seen: Vec<&'static str> = Vec::new();
    for _ in 0..200 {
        cx.simulate_keystrokes(key);
        draw(cx, ws, at);
        let ring = cx.debug_bounds("focus-ring");
        let find = cx.update(|window, cx| ws.read(cx).gx_find_focused(window, cx));
        let hit = ids.iter().copied().find(|id| {
            if *id == "gx-find" {
                return find;
            }
            cx.debug_bounds(id)
                .zip(ring)
                .is_some_and(|(b, r)| b.center() == r.center())
        });
        if let Some(id) = hit {
            if seen.len() > 1 && seen.first() == Some(&id) {
                break;
            }
            seen.push(id);
        }
    }
    seen
}

/// Tab until the ring is inside `list`, a list that is one tab stop.
fn tab_into(cx: &mut VisualTestContext, ws: &Entity<Workspace>, list: &'static str) {
    for _ in 0..200 {
        cx.simulate_keystrokes("tab");
        draw(cx, ws, (1440., 900.));
        let area = cx.debug_bounds(list).expect("drawn");
        if cx
            .debug_bounds("focus-ring")
            .is_some_and(|ring| area.contains(&ring.center()))
        {
            return;
        }
    }
    panic!("Tab never reached {list}");
}

/// A hub note linked with `others` notes, and one note linked with none, on the Graph.
fn open_hub(cx: &mut TestAppContext, others: usize) -> (Entity<Workspace>, &mut VisualTestContext) {
    let mut files: Vec<(String, String)> = (0..others)
        .map(|i| {
            (
                format!("Spoke {i}"),
                format!("# Spoke {i}\n\nOne line. See [[Hub]].\n"),
            )
        })
        .collect();
    files.insert(0, ("Hub".to_owned(), "# Hub\n\nThe middle.\n".to_owned()));
    files.push(("Alone".to_owned(), "# Alone\n\nNo links.\n".to_owned()));
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.gx.onboarding_dismissed = true;
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    (ws, cx)
}

fn pick_hub(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        let hub = w
            .entries
            .iter()
            .find(|e| e.title == "Hub")
            .map(|e| e.meta.rel.clone())
            .expect("the hub");
        w.gx_select(Some(hub), cx);
    });
    draw(cx, ws, (1440., 900.));
    draw(cx, ws, (1440., 900.));
}

/// A click on the open note, which the Graph marks by itself: its side card opens.
fn pick_the_marked_note(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        let marked = w.gx.selected.clone().expect("the open note is marked");
        w.gx_select(Some(marked), cx);
    });
    draw(cx, ws, (1440., 900.));
    draw(cx, ws, (1440., 900.));
}

/// The open note is marked on the picture and opens no side panel: the picture has the room until
/// the person picks a note, and has it back when they let go of it.
#[gpui::test]
fn the_side_panel_waits_for_a_picked_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.selected.is_some(), "the open note is marked");
        let scene = w.gx.scene.as_ref().expect("a scene");
        assert!(!w.gx_has_side(scene), "and opens no panel");
    });
    assert!(cx.debug_bounds("gx-side").is_none());
    pick_hub(cx, &ws);
    assert!(cx.debug_bounds("gx-side").is_some(), "a pick opens it");
    ws.update(cx, |w, cx| w.gx_select(None, cx));
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(!w.gx_has_side(w.gx.scene.as_ref().expect("a scene")))
    });
}

/// Tab and ⇧Tab take every control of the Graph's bar in the order they are seen, with a ring on
/// each (the field has its caret). Links and Table are one stop, as the app's other switches are.
#[gpui::test]
fn tab_takes_the_graph_bar_in_the_order_it_is_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    for (width, bar) in [
        (
            1440.,
            &[
                "sidebar-toggle",
                "nav-back",
                "gx-scope",
                "gx-find",
                "lay-links",
                "gx-pill-tb-tens",
                "tb-new-note",
                "gx-more",
                "graph-close",
            ][..],
        ),
        (
            660.,
            &[
                "sidebar-toggle",
                "nav-back",
                "gx-scope",
                "gx-find-btn",
                "lay-links",
                "tb-new-note",
                "gx-more",
                "graph-close",
            ][..],
        ),
    ] {
        draw(cx, &ws, (width, 900.));
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            tab_round(cx, &ws, (width, 900.), "tab", bar),
            bar,
            "{width}"
        );
        let mut back = tab_round(cx, &ws, (width, 900.), "shift-tab", bar);
        back.reverse();
        assert_eq!(back, bar, "⇧Tab at {width}");
    }
}

/// Past the bar, Tab takes the chips, what lies on the canvas, the side card and the strip.
#[gpui::test]
fn tab_takes_the_graph_page_in_the_order_it_is_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    pick_hub(cx, &ws);
    ws.update(cx, |w, cx| {
        w.gx.depth = 1;
        w.gx.toggle(crate::delu_graph::ui::scene::Filter::Similar);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let page: Vec<&'static str> = [
        "graph-close",
        "gx-chip-1",
        "gx-chip-2",
        "gx-chip-3",
        "gx-chip-4",
        "gx-chip-5",
        "gx-chip-6",
        "gx-chip-7",
        "gx-chip-8",
        "gx-chip-more",
        "ob-tens",
        "ob-ok",
        "gx-loose-title",
        "gx-lrow-0",
        "gx-loose-pill",
        "z-in",
        "z-out",
        "z-fit",
        "sp-open",
        "sp-focus",
        "sp-path",
        "dp-1",
        "st-all",
    ]
    .into_iter()
    .filter(|id| cx.debug_bounds(id).is_some())
    .collect();
    for id in ["gx-chip-1", "z-in", "sp-open", "dp-1", "st-all"] {
        assert!(page.contains(&id), "{id} is drawn: {page:?}");
    }
    assert_eq!(tab_round(cx, &ws, (1440., 900.), "tab", &page), page);
}

#[gpui::test]
fn the_keyboard_works_the_graphs_switches_and_chips(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::{ALL_ON, Filter};
    let (ws, cx) = open_hub(cx, 3);
    let mode = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.gx.mode);
    let ringed = |cx: &mut VisualTestContext, id: &'static str| {
        let control = cx.debug_bounds(id).expect(id);
        cx.debug_bounds("focus-ring")
            .is_some_and(|ring| ring.center() == control.center())
    };

    tab_to(cx, &ws, "lay-links");
    cx.simulate_keystrokes("right");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(mode(cx), Mode::Table, "the arrow picks Table");
    assert!(ringed(cx, "lay-table"));
    cx.simulate_keystrokes("left");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(mode(cx), Mode::Graph);

    tab_to(cx, &ws, "gx-pill-tb-tens");
    activate(cx, &ws, "enter");
    assert_eq!(mode(cx), Mode::Tensions, "Return presses Tensions");
    activate(cx, &ws, "space");
    assert_eq!(mode(cx), Mode::Graph, "and Space");

    activate(cx, &ws, "space");
    tab_to(cx, &ws, "vr-All notes");
    cx.simulate_keystrokes("right");
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| w.gx.only_this), "Only this note");
    tab_to(cx, &ws, "gx-crumb-graph");
    activate(cx, &ws, "enter");
    assert_eq!(mode(cx), Mode::Graph, "back by its crumb");

    let similar = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.gx.mask & Filter::Similar.bit() != 0)
    };
    assert!(similar(cx));
    tab_to(cx, &ws, "gx-chip-2");
    activate(cx, &ws, "space");
    assert!(!similar(cx), "Space presses a chip");
    tab_to(cx, &ws, "st-all");
    activate(cx, &ws, "enter");
    assert_eq!(ws.read_with(cx, |w, _| w.gx.mask), ALL_ON);
}

/// Loose notes and the Table's rows are each one tab stop, so Return opens a row even after the
/// keyboard has been on a button.
#[gpui::test]
fn the_keyboard_opens_a_loose_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    let opener = if cx.debug_bounds("gx-loose-title").is_some() {
        "gx-loose-title"
    } else {
        "gx-loose-pill"
    };
    tab_to(cx, &ws, opener);
    activate(cx, &ws, "enter");
    assert!(ws.read_with(cx, |w, _| w.gx.loose_open));
    tab_into(cx, &ws, "gx-loose-rows");
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| w.view == View::Doc), "it is open");
}

#[gpui::test]
fn the_keyboard_sorts_the_table_and_opens_a_row(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Table, cx));
    draw(cx, &ws, (1440., 900.));
    tab_to(cx, &ws, "th-0");
    let sort = ws.read_with(cx, |w, _| w.gx.sort);
    activate(cx, &ws, "enter");
    assert_ne!(
        ws.read_with(cx, |w, _| w.gx.sort),
        sort,
        "the header's Return"
    );
    assert!(
        ws.read_with(cx, |w, _| w.view == View::Graph),
        "opens no row"
    );
    tab_into(cx, &ws, "gx-table-rows");
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(ws.read_with(cx, |w, _| w.gx.table_row), 1);
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| w.view == View::Doc), "it is open");
}

#[gpui::test]
fn the_keyboard_works_the_side_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    pick_hub(cx, &ws);
    ws.update(cx, |w, cx| {
        w.gx.depth = 1;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    tab_to(cx, &ws, "dp-1");
    cx.simulate_keystrokes("right");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(ws.read_with(cx, |w, _| w.gx.depth), 2);
    tab_to(cx, &ws, "sp-path");
    activate(cx, &ws, "space");
    assert!(
        ws.read_with(cx, |w, _| w.gx.path.is_some()),
        "a path starts"
    );
    tab_to(cx, &ws, "pp-cancel");
    activate(cx, &ws, "enter");
    assert!(ws.read_with(cx, |w, _| w.gx.path.is_none()));
}

/// A card below the fold of the side card is scrolled into sight as the keyboard reaches it.
#[gpui::test]
fn the_side_card_scrolls_to_what_the_keyboard_is_on(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 14);
    pick_hub(cx, &ws);
    assert!(
        ws.read_with(cx, |w, _| w.gx.list_scroll.max_offset().y > px(0.)),
        "the list is longer than the card"
    );
    cx.update(|window, cx| {
        let root = ws.read(cx).focus.clone();
        window.focus(&root, cx);
    });
    // back from the window's start: its last control, the last card's
    cx.simulate_keystrokes("shift-tab");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let ring = cx.debug_bounds("focus-ring").expect("a ring");
    let card = cx.debug_bounds("gx-side").expect("the side card");
    assert!(
        card.contains(&ring.center()) && ring.bottom() <= card.bottom() + px(4.),
        "in sight: {ring:?} in {card:?}"
    );
}

/// Where the window is short the strip's words are cut, and "Show all" stays on it.
#[gpui::test]
fn a_narrow_graph_strip_keeps_show_all_on_screen(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    pick_hub(cx, &ws);
    ws.update(cx, |w, cx| {
        // the scope adds its own line to the strip, the longest there is
        w.gx.scope.scope = crate::delu_graph::ui::scope::Scope::EditedWithin { days: 30 };
        w.gx.toggle(crate::delu_graph::ui::scene::Filter::Similar);
        cx.notify();
    });
    draw(cx, &ws, (600., 900.));
    draw(cx, &ws, (600., 900.));
    let link = cx.debug_bounds("st-all").expect("Show all");
    assert!(link.right() <= px(600.), "{link:?}");
}

/// A set from the Graph's row that is no chip's leaves no chip on: the figures then say what is
/// listed, so a kind switched off is not counted.
#[gpui::test]
fn connections_counts_what_is_listed_with_tensions_off(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::{ALL_ON, Filter};
    let (ws, cx) = open_with_a_tension(cx);
    draw_until_graph_built(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let me = ws.read_with(cx, |w, _| w.reader.path.clone().expect("a note"));
    let (all, off) = ws.read_with(cx, |w, cx| {
        (
            w.gx_counts_under(ALL_ON, &me, cx),
            w.gx_counts_under(ALL_ON & !Filter::Pulls.bit(), &me, cx),
        )
    });
    assert!(all.tensions > 0, "the fixture has a tension: {all:?}");
    assert_eq!(off.tensions, 0, "{off:?}");
    assert_eq!(off.all, all.all - all.tensions, "{all:?} {off:?}");
    assert_eq!((off.similar, off.links), (all.similar, all.links));
}

#[gpui::test]
fn a_shared_tag_in_connections_is_one_line(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Parking", "Newsletter"]
        .into_iter()
        .map(|n| {
            (
                n.to_owned(),
                format!("---\ntags: [everything-about-cities-and-their-streets]\n---\n# {n}\n\nOne line.\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw_until_graph_built(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let tag = cx.debug_bounds("gx-tag-2").expect("the shared tag");
    assert!(
        tag.size.height < px(26.),
        "name and count side by side: {tag:?}"
    );
}

/// The strip's last words are the first to go where it is short; they never push a link off.
#[gpui::test]
fn the_graph_strip_keeps_its_last_words_only_where_they_fit(cx: &mut TestAppContext) {
    let (ws, cx) = open_hub(cx, 3);
    draw(cx, &ws, (1440., 900.));
    assert_inside(cx, "gx-strip", "st-device");
    ws.update(cx, |w, cx| {
        w.gx.toggle(crate::delu_graph::ui::scene::Filter::Similar);
        cx.notify();
    });
    draw(cx, &ws, (600., 900.));
    draw(cx, &ws, (600., 900.));
    let strip = cx.debug_bounds("gx-strip").expect("the strip");
    let link = cx.debug_bounds("st-all").expect("Show all");
    let words = cx.debug_bounds("st-device").expect("laid out");
    assert!(link.right() <= strip.right(), "{link:?}");
    assert!(
        words.right() <= strip.right() && words.left() >= link.right(),
        "whole, or wrapped out of the line: {words:?} {link:?}"
    );
}

/// The picture is fitted beside the first-open card. When the card goes it takes the whole page,
/// once; a picture the person moved stays where they put it.
#[gpui::test]
fn closing_the_first_open_card_fits_a_picture_nobody_moved(cx: &mut TestAppContext) {
    let wide = (1352., 900.);
    let files: Vec<(String, String)> = (0..14)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nSee [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 14,
                    (i + 3) % 14
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    crate::delu_graph::ui::canvas::force_camera_off(true);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, wide);
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            draw(cx, &ws, wide);
            cx.run_until_parked();
        }
    };
    let cam =
        |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.gx.cam.get().expect("a camera"));
    let got_it = |cx: &mut VisualTestContext| {
        let ok = cx.debug_bounds("ob-ok").expect("the card is up");
        cx.simulate_click(ok.center(), gpui::Modifiers::none());
    };
    settle(cx);
    let whole = ws.update(cx, |w, cx| {
        let scene = w.gx_scene(cx).expect("a scene");
        scene.fit(w.gx.size.get(), 72.)
    });
    let beside = cam(cx);
    assert!(beside.x < whole.x, "it stands right of the card");
    got_it(cx);
    settle(cx);
    let after = cam(cx);
    assert!(
        (after.zoom - whole.zoom).abs() < 1e-3 && (after.x - whole.x).abs() < 1e-2,
        "the whole page: {after:?} against {whole:?}"
    );

    // the card again, and this time the person zooms before they close it
    ws.update(cx, |w, cx| {
        w.gx.onboarding_dismissed = false;
        w.set_pref(|p| p.graph.onboarded = false, cx);
        cx.notify();
    });
    settle(cx);
    ws.update(cx, |w, cx| w.gx_fit(cx));
    settle(cx);
    assert!((cam(cx).x - beside.x).abs() < 1e-2, "beside the card again");
    ws.update(cx, |w, cx| w.gx_zoom(1.3, None, cx));
    settle(cx);
    let moved = cam(cx);
    got_it(cx);
    settle(cx);
    assert_eq!(cam(cx), moved, "their picture is left alone");
    crate::delu_graph::ui::canvas::force_camera_off(false);
}
