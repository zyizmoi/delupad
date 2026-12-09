//! Graph zoom, navigation, strip, scope and cards.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    SIZES, assert_inside, draw, draw_graph_until_ready, open, open_files, open_files_with,
    open_library, open_with_note, open_with_two_notes,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use gpui::{Entity, TestAppContext, VisualTestContext, px};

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
