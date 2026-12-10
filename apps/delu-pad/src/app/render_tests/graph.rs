//! Graph zoom, navigation, strip, scope and cards.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    GraphNoticeAndRow, GraphTopReason, SIZES, assert_inside, draw, draw_graph_until_ready,
    note_place, open, open_files, open_files_with, open_library, open_with_a_tension,
    open_with_note, open_with_text, open_with_two_notes, phone_graph_point,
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
        for m in [Mode::Graph, Mode::Tensions, Mode::Proposed, Mode::Table] {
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

/// Table, Tensions and the Graph are places in the history: Back steps through them in order (QA 26).
#[gpui::test]
fn back_steps_through_the_graph_views_in_order(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Table, cx));
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Tensions, cx));
    draw(cx, &ws, (1360., 900.));
    let back = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        });
        draw(cx, ws, (1360., 900.));
    };
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!((w.view, w.gx.mode), (View::Graph, Mode::Table));
    });
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!((w.view, w.gx.mode), (View::Graph, Mode::Graph));
    });
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "the note it came from")
    });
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
/// and lands a drag where it did (`docs/plans/note-page-element.md`).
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

/// The graph notice is a way to turn on earlier-note search, so it opens the Delu page where that
/// row lives, not Vault and files. Today it opens the library page and this test catches it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_graph_meaning_notice_opens_the_earlier_note_search_row(cx: &mut TestAppContext) {
    use crate::settings::Page;

    let (ws, cx) = open_with_two_notes(cx);
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphNoticeAndRow(for_view));
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.run_until_parked();
    let button = cx
        .debug_bounds("gx-notice-btn")
        .expect("the notice is drawn while earlier-note search is off");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.settings_page,
            Page::Reader,
            "Turn on leads to the earlier-note search row"
        );
    });
    assert!(
        cx.debug_bounds("search-meaning").is_some(),
        "the Delu page draws the earlier-note search row"
    );
}

/// The browser build cannot run earlier-note search: the graph switches say so and are inert,
/// while the saved preference is untouched. Today they draw on and clickable.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_web_capability_shows_similar_rows_as_desktop_only(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};

    set_for_test(Some(MeaningSearch::DesktopOnly));
    let (ws, cx) = open_with_note(cx);
    let before = crate::settings::prefs().graph.similar;
    ws.update(cx, |w, cx| w.open_settings(Page::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("graph-similar-desktop-only").is_some(),
        "the row says why the browser cannot search by meaning"
    );
    let switch = cx
        .debug_bounds("graph-similar")
        .expect("the similar-notes switch is drawn");
    cx.simulate_click(switch.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        crate::settings::prefs().graph.similar,
        before,
        "a disabled row does not write the saved preference"
    );
    set_for_test(None);
}

/// Meaning stays disabled until v1.1, but its hover reason is on the control itself.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_meaning_tab_carries_its_reason(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphTopReason(for_view));
    cx.simulate_resize(size(px(1360.), px(700.)));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("gx-meaning-reason").is_some(),
        "the disabled Meaning tab has a hover reason"
    );
}

/// Slice 11 (E1), as amended by Connections slice A: the panel's List opens with Linked here —
/// quoted lines first — and a quoted line previews in place; only its Open button opens the
/// linking note at its block, with the quoted words selected.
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
        cx.debug_bounds("gx-linked-here").is_some(),
        "Linked here heads the panel List"
    );
    let line = cx
        .debug_bounds("gx-linked-line-0-0")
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
        "a tap on a Linked here line previews, it never navigates"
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

/// Slice 11 (E1): the panel's three tabs switch its body, and at 1440 the panel is the
/// 340 px column at the window's right edge with the note's measure intact beside it —
/// the margin's place, never a sheet over the text.
#[gpui::test]
fn the_connections_panel_tabs_switch_and_stand_beside_the_note(cx: &mut TestAppContext) {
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
            && (f32::from(panel.size.width) - 340.).abs() <= 1.,
        "the 340 column at the window's right edge: {panel:?}"
    );
    let text = cx
        .debug_bounds("page-text")
        .expect("the note still stands beside the panel");
    assert!(
        text.right() < panel.origin.x - px(40.),
        "the measure keeps its gutter: text {text:?}, panel {panel:?}"
    );
    assert!(cx.debug_bounds("cx-seg-List").is_some(), "the List tab");
    assert!(
        cx.debug_bounds("cx-seg-Tensions").is_some(),
        "the Tensions tab"
    );
    assert!(
        cx.debug_bounds("gx-panel-tensions").is_none(),
        "List first, no tensions body"
    );
    // Tensions: this note's tensions, carded as on the Graph page
    let seg = cx
        .debug_bounds("cx-seg-Tensions")
        .expect("the Tensions tab");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-panel-tensions").is_some(),
        "the Tensions tab shows this note's tensions"
    );
    assert!(
        cx.debug_bounds("gx-tension-card-0").is_some(),
        "the seeded tension is carded in the panel"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.panel_tab),
        crate::delu_graph::ui::PanelTab::Tensions
    );
    // Graph: the local map replaces the tensions body
    let seg = cx.debug_bounds("cx-seg-Graph").expect("the Graph tab");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-panel-tensions").is_none(),
        "off Tensions on the Graph tab"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.panel_tab),
        crate::delu_graph::ui::PanelTab::Graph
    );
    // List again
    let seg = cx.debug_bounds("cx-seg-List").expect("the List tab");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.panel_tab),
        crate::delu_graph::ui::PanelTab::List
    );
}

/// Slice 11 (E1): ⌘⇧C has one destination — with a note open it toggles the per-note panel
/// from the note and from a list view alike, never the full Graph.
#[gpui::test]
fn toggle_connections_toggles_the_panel_from_any_view(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_toggle_panel(cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "on, from the note"
    );
    ws.update(cx, |w, cx| w.gx_toggle_panel(cx));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "off again, from the note"
    );
    ws.update(cx, |w, cx| w.show_view(View::Pinned, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_toggle_panel(cx));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "on, from the Pinned page (the note is still open underneath)"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Pinned,
        "the Pinned page did not become the Graph"
    );
    ws.update(cx, |w, cx| w.gx_toggle_panel(cx));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "off, from the Pinned page"
    );
}

/// Slice 11 (E1): with no note open, ⌘⇧C opens the Graph — the panel has nothing to show.
#[gpui::test]
fn toggle_connections_without_a_note_opens_the_graph(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_toggle_panel(cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Graph,
        "no note open: the Graph"
    );
}

/// Slice 11 (E1): on the phone the panel is the sheet over the note's foot, and its tabs —
/// Tensions included — are reachable there.
#[gpui::test]
fn the_phone_connections_sheet_carries_the_tensions_tab(cx: &mut TestAppContext) {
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
    let seg = cx
        .debug_bounds("cx-seg-Tensions")
        .expect("the Tensions tab in the sheet");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-tensions").is_some(),
        "this note's tensions in the sheet"
    );
    assert!(
        cx.debug_bounds("gx-tension-card-0").is_some(),
        "the seeded tension is carded in the sheet"
    );
    let seg = cx
        .debug_bounds("cx-seg-List")
        .expect("the List tab in the sheet");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-tensions").is_none(),
        "back to List in the sheet"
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
    crate::delu_sync::prefs::set_meaning_for_test(None);
    set_for_test(None);
}

/// Slice D: opt-in is off by default. The group shows its off state, the consent card
/// appears only on the Turn on tap, and declining leaves the preference false.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn opt_in_default_is_off(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::set_for_test;
    crate::delu_sync::prefs::set_meaning_for_test(Some(false));
    set_for_test(None);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-off").is_some(),
        "the off state heads the list at 1440"
    );
    assert!(
        cx.debug_bounds("gx-live-consent").is_none(),
        "no consent card until Turn on"
    );
    assert!(
        cx.debug_bounds("tb-conn-live-dot").is_none(),
        "no signal dot while off"
    );
    let turn_on = cx
        .debug_bounds("gx-live-turn-on")
        .expect("the Turn on button");
    cx.simulate_click(turn_on.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-consent").is_some(),
        "consent appears on the tap"
    );
    assert!(
        !crate::delu_sync::prefs::get().meaning_search,
        "showing consent does not turn it on"
    );
    let not_now = cx
        .debug_bounds("gx-live-not-now")
        .expect("the Not now button");
    cx.simulate_click(not_now.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-consent").is_none(),
        "declined: card gone"
    );
    assert!(
        !crate::delu_sync::prefs::get().meaning_search,
        "declining leaves the preference false"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-live-off").is_some(),
        "the off state heads the sheet at 390"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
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
    // Model ready, nothing close yet. Which no-hits state renders (indexing vs
    // empty) depends on the harness build's timing and the download spawn, so this
    // asserts the group itself; every state's derivation is unit-tested beside the
    // panel code (`live_state_covers_every_group_state`).
    ws.update(cx, |w, _cx| {
        w.sync.embed = crate::delu_sync::EmbedPhase::Ready;
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-group").is_some(),
        "the live group heads the list at 1440"
    );
    // The head meta rides its own line under the title and stays inside the panel
    // at desktop width (inline, it ran past the panel edge: owner, screenshots).
    assert_inside(cx, "gx-panel", "gx-live-head-meta");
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
        }];
        cx.notify();
        w.sync.embed = crate::delu_sync::EmbedPhase::Ready;
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-live-hit-0").is_some(),
        "hit row at 1440"
    );
    assert!(
        cx.debug_bounds("gx-live-quote-0").is_some(),
        "passage quoted word for word"
    );
    assert!(
        cx.debug_bounds("tb-conn-live-dot").is_some(),
        "desktop Links dot"
    );
    assert!(
        cx.debug_bounds("gx-live-subline").is_some(),
        "header subline"
    );
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("gx-live-hit-0").is_some(), "hit row at 390");
    assert!(
        cx.debug_bounds("phone-conn-live-dot").is_some(),
        "phone Links dot"
    );
    assert_inside(cx, "gx-panel-sheet", "gx-live-head-meta");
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
        }];
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let no = cx.debug_bounds("gx-live-no-0").expect("Not related button");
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

/// Slice A: a tap on a Connections row — panel at 1440, sheet at 390, and a mini-graph
/// (compass) node — previews in place and never navigates: the note, its caret and its
/// scroll do not move. Tapping the row again closes the preview.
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
    // a mini-graph node in the panel's Graph tab previews too, never navigates
    let seg = cx.debug_bounds("cx-seg-Graph").expect("the Graph tab");
    cx.simulate_click(seg.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    let node = [
        "gx-compass-node-0",
        "gx-compass-node-1",
        "gx-compass-node-2",
        "gx-compass-node-3",
        "gx-compass-node-4",
        "gx-compass-node-5",
        "gx-compass-node-6",
        "gx-compass-node-7",
        "gx-compass-node-8",
        "gx-compass-node-9",
        "gx-compass-node-10",
        "gx-compass-node-11",
        "gx-compass-node-12",
        "gx-compass-node-13",
        "gx-compass-node-14",
        "gx-compass-node-15",
    ]
    .iter()
    .find_map(|name| cx.debug_bounds(name))
    .expect("a compass neighbour hit");
    cx.simulate_click(node.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        before_id,
        "a mini-graph node tap did not navigate"
    );
}

/// Slice A: Open from a preview goes to the note with the quoted words highlighted; Back
/// restores the note and the panel state it was left in — open, its tab, its scroll and
/// the expanded row.
#[gpui::test]
fn back_restores_panel_state(cx: &mut TestAppContext) {
    // Thirty notes link to Parking, so the panel's list is far taller than its pane
    // and a scroll offset of -37 stands inside it (a short list clamps to 0).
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
    // whichever linker heads the drawn Linked here list is the one line 0-0 names
    let first_linker = ws
        .update(cx, |w, _| w.gx_linked_lines().first().map(|b| b.id.clone()))
        .expect("a linking note heads the list");
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let parking_place = ws.read_with(cx, note_place);
    let line = cx
        .debug_bounds("gx-linked-line-0-0")
        .expect("the linking note's quoted line");
    cx.simulate_click(line.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "the line previews in place"
    );
    // the panel scrolled a little before Open: Back must bring that scroll back. Draw
    // after scrolling so the Open button's bounds are the scrolled ones.
    ws.update(cx, |w, cx| {
        w.gx.scroll.set_offset(point(px(0.), px(-37.)));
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
            w.gx.panel_tab,
            crate::delu_graph::ui::PanelTab::List,
            "Back restored the panel tab"
        );
        assert_eq!(
            f32::from(w.gx.scroll.offset().y),
            -37.,
            "Back restored the panel scroll"
        );
        assert_eq!(note_place(w, cx), parking_place, "the caret came back too");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-preview").is_some(),
        "Back restored the expanded row's preview"
    );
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
    ws.update(cx, |w, cx| {
        assert!(w.close_connections(cx), "the first Esc is the compare's");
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
    ws.update(cx, |w, cx| {
        assert!(w.close_connections(cx), "the second Esc is the preview's");
        assert!(w.gx.note_connections, "the panel survives the second Esc");
    });
    ws.update(cx, |w, cx| {
        assert!(w.close_connections(cx), "the third Esc is the panel's");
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
        .debug_bounds("gx-linked-line-0-0")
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
