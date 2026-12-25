//! Sidebar slide, page measure, crumbs, connections sheet/pill and the quick pages.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

#[cfg(unix)]
use super::PermGuard;
use super::settings::draw_until_view;
use super::{
    assert_inside, crumb_frames_keep_clear_of_the_status, draw, draw_graph_until_ready, open_files,
    open_in_subfolder, open_with_note, open_with_text, phone_touch, select_text,
    sidebar_frames_keep_their_edge, text_blocks,
};
use crate::app::View;
use crate::delu_graph::ui::Mode;
use gpui::{TestAppContext, VisualTestContext, point, px};

/// A move into a folder that cannot be changed shows one message, in plain
/// words: no optimistic Moved underneath the failure, no error number.
#[cfg(unix)]
#[gpui::test]
fn a_failed_move_shows_one_plain_message(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (1440., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    let folder = ws.update(cx, |w, _| {
        w.store
            .create_folder("C", None)
            .expect("the folder is made")
    });
    let dir = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note file")
            .parent()
            .expect("the library folder")
            .join("C")
    });
    let mut guard = PermGuard::new();
    guard.freeze(&dir, 0o555);
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&id), Some(folder), cx)
    });
    let mut titles = Vec::new();
    for _ in 0..24 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        titles = cx.update(|_, cx| crate::design::toast::titles(cx));
        if !titles.is_empty() {
            break;
        }
    }
    guard.thaw();
    // The folder is named as it is on disk.
    assert_eq!(
        titles.len(),
        1,
        "one message, nothing underneath it: {titles:?}"
    );
    let message = &titles[0];
    assert!(
        message.starts_with("Couldn't move this note. The folder ")
            && message.ends_with(" can't be changed."),
        "plain words naming the folder: {message}"
    );
    assert!(
        !message.contains("os error") && !message.contains("Moved"),
        "no error number, no success underneath: {message}"
    );
}

/// A move out of a folder that is locked names that folder, not the one the note was to go to.
#[cfg(unix)]
#[gpui::test]
fn a_move_out_of_a_locked_folder_names_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (1440., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    let (held, other) = ws.update(cx, |w, _| {
        let made = |w: &mut crate::app::Workspace, name| {
            w.store
                .create_folder(name, None)
                .expect("the folder is made")
        };
        (made(w, "Held"), made(w, "Other"))
    });
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&id), Some(held), cx)
    });
    cx.run_until_parked();
    let dir = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note file")
            .parent()
            .expect("its folder")
            .to_path_buf()
    });
    assert!(dir.ends_with("Held"), "{dir:?}");
    let mut guard = PermGuard::new();
    guard.freeze(&dir, 0o555);
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&id), Some(other), cx)
    });
    let mut titles = Vec::new();
    for _ in 0..24 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        titles = cx.update(|_, cx| crate::design::toast::titles(cx));
        if titles.iter().any(|t| t.starts_with("Couldn't")) {
            break;
        }
    }
    guard.thaw();
    assert!(
        titles
            .iter()
            .any(|t| t == "Couldn't move this note. The folder Held can't be changed."),
        "{titles:?}"
    );
}

/// The sheet's Show in graph control leaves the note; a transient sheet does not come back when the
/// note does. Tensions inherits no note layer either.
#[gpui::test]
fn opening_the_graph_from_the_connections_sheet_clears_the_note_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.gx_show_connections(window, cx));
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("cx-show-in-graph")
        .expect("the Connections sheet's Show in graph control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw_until_view(
        cx,
        &ws,
        (390., 844.),
        View::Graph,
        "the sheet opens the Graph",
    );
    ws.read_with(cx, |w, _| {
        assert!(
            !w.gx.note_connections,
            "the note's sheet is cleared on leaving the note"
        );
        assert!(!w.nav_layer_open(), "the Graph has no note layer");
    });
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Tensions, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.nav_layer_open()),
        "Tensions has no note layer"
    );
}

/// B2-12, B2-62: the 620 measure holds with the Connections panel open, and the panel falls back
/// to the sheet where a column would shrink it. The page spreads its air both sides with the
/// sidebar closed (B2-62).
#[gpui::test]
fn the_page_keeps_its_measure_beside_the_panel(cx: &mut TestAppContext) {
    use crate::delu_mobile::metrics::{MarginShape, current_shape};
    let (ws, cx) = open_with_note(cx);
    // 1440, sidebar closed: the composition is centred, not pinned 98 px from the left
    ws.update(cx, |w, _| w.sidebar_open = false);
    draw(cx, &ws, (1440., 900.));
    let text = cx.debug_bounds("page-text").expect("the text column");
    assert!((f32::from(text.origin.x) - 214.).abs() <= 1., "{text:?}");
    assert!((f32::from(text.size.width) - 620.).abs() <= 1., "{text:?}");
    // the sidebar open: the mockup's 98 px inset returns
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1440., 900.));
    let text = cx.debug_bounds("page-text").expect("the text column");
    // the page starts after the sidebar, then the mockup's 98 px inset
    let inset = f32::from(text.origin.x) - crate::theme::SIDEBAR_WIDTH;
    assert!((inset - 98.).abs() <= 1., "{text:?}");
    assert!((f32::from(text.size.width) - 620.).abs() <= 1., "{text:?}");
    // the panel opens beside it: the measure does not move, the margin becomes the gutter
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let panel_text = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        (f32::from(panel_text.size.width) - 620.).abs() <= 1.,
        "{panel_text:?}"
    );
    assert_eq!(current_shape(), MarginShape::Gutter);
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "a column at 1440"
    );
    // 1000 with the sidebar pinned: the panel is the sheet, and the measure is what it was without it
    ws.update(cx, |w, cx| {
        w.gx.note_connections = false;
        cx.notify();
    });
    draw(cx, &ws, (1000., 900.));
    let before = cx.debug_bounds("page-text").expect("the text column");
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1000., 900.));
    let after = cx.debug_bounds("page-text").expect("the text column");
    assert_eq!(
        f32::from(before.size.width),
        f32::from(after.size.width),
        "the panel takes nothing from the measure"
    );
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 1000"
    );
}

/// The block handle ("+" and grip) sits in the editor pane's left gutter, its left edge
/// 48 px left of the text column's edge (`handle_dx`), centred on the block's first line,
/// never over the sidebar: at 1440 the text starts 98 px inside the pane with the sidebar
/// open (214 px with it closed), so a handle anchored to the pane's edge instead of the
/// text's lands on the sidebar's right edge with the sidebar open and snaps to the window
/// edge with it closed, and one anchored to the row top instead of the content top
/// floats in the margin above the block by its collapsed top gap.
#[gpui::test]
fn the_block_handle_sits_in_the_panes_gutter_beside_the_text(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# T\n\n## N\n\none two three\n\nsix seven eight\n");
    let (first, _) = text_blocks(&ws, cx)[0];
    let heading = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| {
                matches!(
                    e.core.kind_of(u.id),
                    Some(crate::model::BlockKind::Heading { level: 2, .. })
                )
            })
            .map(|u| u.id)
            .expect("an H2")
    });
    for (width, open, panel) in [
        (1440., true, false),
        (1440., false, false),
        (1440., true, true),
        (1024., true, false),
        (1024., false, false),
    ] {
        ws.update(cx, |w, cx| {
            w.sidebar_open = open;
            w.sidebar_auto_hidden = false;
            w.sidebar_user = true;
            w.gx.note_connections = panel;
            cx.notify();
        });
        draw(cx, &ws, (width, 900.));
        // a hovered paragraph, as a pointer resting on it leaves it
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.hover = Some(first);
                e.typing = false;
                cx.notify();
            });
        });
        draw(cx, &ws, (width, 900.));
        let pane = cx.debug_bounds("page").expect("the editor pane");
        let text = cx.debug_bounds("page-text").expect("the text column");
        let handle = cx
            .debug_bounds("block-handle")
            .expect("the handle is drawn");
        let dims = || {
            format!(
                "at {width} sidebar_open={open} panel={panel}: pane={pane:?} text={text:?} handle={handle:?}"
            )
        };
        assert!(
            f32::from(handle.left()) >= f32::from(pane.left()) - 0.5,
            "the handle starts inside the pane, {}",
            dims()
        );
        assert!(
            f32::from(handle.right()) <= f32::from(pane.right()) + 0.5,
            "the handle ends inside the pane, {}",
            dims()
        );
        assert!(
            f32::from(handle.right()) <= f32::from(text.left()) + 0.5,
            "the handle sits left of the text, {}",
            dims()
        );
        assert!(
            (f32::from(text.left()) - f32::from(handle.left()) - 48.).abs() <= 1.,
            "the handle's left edge is 48 px left of the text edge, {}",
            dims()
        );
        let centre = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&first).expect("the paragraph was laid out");
            f32::from(l.position_for(0).y) + f32::from(l.line_height) / 2.
        });
        assert!(
            (f32::from(handle.top()) + 13. - centre).abs() <= 2.,
            "the paragraph handle centres on its first line (want centre {centre}), {}",
            dims()
        );
        // the H2: centred on its first line too, and inside the pane
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.hover = Some(heading);
                e.typing = false;
                cx.notify();
            });
        });
        draw(cx, &ws, (width, 900.));
        let handle = cx
            .debug_bounds("block-handle")
            .expect("the heading handle is drawn");
        let centre = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&heading).expect("the heading was laid out");
            f32::from(l.position_for(0).y) + f32::from(l.line_height) / 2.
        });
        assert!(
            f32::from(handle.left()) >= f32::from(pane.left()) - 0.5
                && f32::from(handle.right()) <= f32::from(text.left()) + 0.5,
            "the heading handle sits in the pane gutter left of the text, \
             at {width} sidebar_open={open} panel={panel}: pane={pane:?} text={text:?} handle={handle:?}"
        );
        assert!(
            (f32::from(handle.top()) + 13. - centre).abs() <= 2.,
            "the heading handle centres on its first line (want centre {centre}), \
             at {width} sidebar_open={open} panel={panel}: handle={handle:?}"
        );
    }
}

/// Motion v2 step 3: the note's room changes once, when the sidebar's move lands. Until then the
/// page keeps the layout it had (the text column is never re-wrapped per frame) and only its paint
/// offset glides; the measure is the same in both rooms. The dev clock steps the move.
#[gpui::test]
fn the_sidebar_glides_the_page_without_relaying_it_out(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    let closed = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        (f32::from(closed.size.width) - 620.).abs() <= 1.,
        "{closed:?}"
    );
    // the user's toggle, frozen on its first frame
    eprintln!(
        "switch before toggle: {}",
        crate::design::motion::reflow_animates()
    );
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        cx.debug_bounds("page-text"),
        Some(closed),
        "the room has not changed on the first frame"
    );
    // mid-move (75 ms of the 300 ms spring): the measure is unchanged and the page has glided
    // toward the room by exactly the paint offset, so the layout was not run again
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(75)));
    draw(cx, &ws, (1440., 900.));
    let mid = cx.debug_bounds("page-text").expect("the text column");
    assert_eq!(mid.size, closed.size, "the measure never changes");
    let mid_slide = crate::delu_mobile::metrics::slide();
    assert!(
        mid_slide > 60. && mid_slide < 200.,
        "the page glides right: {mid_slide}"
    );
    assert!(
        (mid.origin.x - (closed.origin.x + px(mid_slide))).abs() <= px(1.),
        "the movement is the paint offset, not a relayout: {closed:?} -> {mid:?} at {mid_slide}"
    );
    assert_eq!(mid.origin.y, closed.origin.y);
    // it lands: one relayout, the offset is gone, and the measure is unchanged
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    let open = cx.debug_bounds("page-text").expect("the text column");
    assert!((f32::from(open.size.width) - 620.).abs() <= 1., "{open:?}");
    assert!(
        open.origin.x > closed.origin.x + px(100.),
        "the room moved the page right, not its wrap: {closed:?} -> {open:?}"
    );
    // and it is where the glide had already put it, within the one settle's own correction
    assert!(
        (open.origin.x - (closed.origin.x + px(124.))).abs() <= px(12.),
        "the settle is the glide's end: {closed:?} -> {open:?}"
    );
    crate::design::motion::freeze(None);
}

/// A second ⌘\\ during the move turns the room around from where it is; the page never jumps to
/// either end, and the room ends where the second toggle asked.
#[gpui::test]
fn a_second_sidebar_toggle_turns_the_room_around(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    let closed = cx.debug_bounds("page-text").expect("the text column");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(120)));
    draw(cx, &ws, (1440., 900.));
    let mid = crate::delu_mobile::metrics::slide();
    assert!(mid > 0., "on its way in: {mid}");
    // ⌘\\ again, mid-flight
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    let turned = crate::delu_mobile::metrics::slide();
    assert!(
        turned > 0. && turned <= mid + 0.5,
        "it turns, it does not restart: {mid} -> {turned}"
    );
    assert_eq!(
        cx.debug_bounds("page-text").map(|b| b.size),
        Some(closed.size),
        "the measure is the same through the turn"
    );
    // it comes back to the closed room and stops
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    assert!(!ws.read_with(cx, |w, _| w.sidebar_open));
    assert_eq!(cx.debug_bounds("page-text"), Some(closed));
    crate::design::motion::freeze(None);
}

/// The owner's flicker: mid-open or mid-close the margin cards were drawn over the body text, and
/// on the landing frame the page sat a half-room off until a later notify. Frame by frame at
/// 1440×900: every card stays right of the text column, the text's left edge only moves one way,
/// and the landing frame is already the rest layout; the bar's title and the status bar's path
/// glide with the room and land with it, in both directions.
#[gpui::test]
fn the_sidebar_move_keeps_every_element_in_step(cx: &mut TestAppContext) {
    #[derive(Clone, Debug)]
    struct Snapshot {
        text: gpui::Bounds<gpui::Pixels>,
        title: gpui::Bounds<gpui::Pixels>,
        /// The folder word, when the fold plan shows it.
        crumb: Option<gpui::Bounds<gpui::Pixels>>,
        /// The reader status group (the words the crumb must never print over).
        status: gpui::Bounds<gpui::Pixels>,
        path: gpui::Bounds<gpui::Pixels>,
        cards: Vec<gpui::Bounds<gpui::Pixels>>,
    }
    let text = include_str!(
        "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::NotConnected;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let cards: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| format!("mn-card-{}", c.id))
            .collect()
    });
    assert!(
        cards.len() >= 2,
        "a margin note to follow the text: {cards:?}"
    );
    // older than the arrival drift (D3): the move must not be confused with an entrance
    ws.update(cx, |w, _| {
        for c in &mut w.reader.cards {
            c.at -= 10_000;
        }
    });
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (1440., 900.));
    let closed_rest = {
        let (t, title, crumb, status, path) = cx.update(|window, _| {
            (
                window.debug_bounds("page-text").expect("the text column"),
                window.debug_bounds("top-bar-title").expect("the title"),
                window.debug_bounds("top-bar-crumb"),
                window
                    .debug_bounds("reader-status")
                    .expect("the reader status"),
                window.debug_bounds("status-path").expect("the status path"),
            )
        });
        Snapshot {
            text: t,
            title,
            crumb,
            status,
            path,
            cards: Vec::new(),
        }
    };
    let one = |cx: &mut VisualTestContext| -> Snapshot {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let get = |name: &str| {
                window
                    .debug_bounds(name)
                    .unwrap_or_else(|| panic!("{name} is drawn"))
            };
            Snapshot {
                text: get("page-text"),
                title: get("top-bar-title"),
                crumb: window.debug_bounds("top-bar-crumb"),
                status: get("reader-status"),
                path: get("status-path"),
                cards: cards.iter().map(|id| get(id)).collect(),
            }
        })
    };
    // The glide is the crumb row's: the folder's own width is a plan decision
    // that may fold as the room changes, so the title's left edge alone is not
    // the moving part.
    let row = |s: &Snapshot| s.crumb.map_or(s.title.left(), |c| c.left());
    let in_step = |s: &Snapshot, what: &str| {
        // Web QA 63: the moving leading cluster must never print over the reader status.
        assert!(
            s.title.right() <= s.status.left(),
            "{what}: the title is over the status: title {:?}, status {:?}",
            s.title,
            s.status
        );
        if let Some(crumb) = s.crumb {
            assert!(
                crumb.right() <= s.status.left(),
                "{what}: the folder is over the status: {crumb:?}, status {:?}",
                s.status
            );
        }
        for (i, card) in s.cards.iter().enumerate() {
            assert!(
                card.left() >= s.text.right() - px(0.5),
                "{what}: card {i} is over the text: card {card:?}, text {:?}",
                s.text
            );
        }
        assert_eq!(s.cards.len(), cards.len(), "{what}: every card is drawn");
        // the cards and the text are one sheet: their distance never changes through the move
        let first = s.cards[0].left() - s.text.left();
        for (i, card) in s.cards.iter().enumerate() {
            assert!(
                (card.left() - s.text.left() - first).abs() <= px(1.),
                "{what}: card {i} left the text ({:?} vs {first:?})",
                card.left() - s.text.left()
            );
        }
    };
    // Opening: one frame at each step of the 300 ms move, then the landing.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut frames = vec![one(cx)];
    assert_eq!(
        frames[0].text, closed_rest.text,
        "the first frame has not moved the page"
    );
    assert_eq!(row(&frames[0]), row(&closed_rest), "nor the crumb row");
    assert_eq!(
        frames[0].path.left(),
        closed_rest.path.left(),
        "nor the status bar"
    );
    in_step(&frames[0], "open 0");
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let now = one(cx);
        in_step(&now, &format!("open {ms}"));
        assert!(
            now.text.left() >= frames.last().expect("a frame").text.left() - px(0.01),
            "the text column went back at {ms} ms: {:?}",
            now.text
        );
        assert!(
            row(&now) >= row(frames.last().expect("a frame")) - px(0.01),
            "the crumb row went back at {ms} ms: {:?}",
            now.title
        );
        assert!(
            now.path.left() >= frames.last().expect("a frame").path.left() - px(0.01),
            "the status path went back at {ms} ms: {:?}",
            now.path
        );
        frames.push(now);
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, (1440., 900.));
    let open_rest = one(cx);
    let landed = frames.last().expect("the last frame");
    for (name, at, rest) in [
        ("the text column", landed.text, open_rest.text),
        ("the status path", landed.path, open_rest.path),
    ] {
        assert!(
            (at.left() - rest.left()).abs() <= px(1.),
            "{name} landed a jump away: {at:?} vs {rest:?}"
        );
    }
    assert!(
        (row(landed) - row(&open_rest)).abs() <= px(1.),
        "the crumb row landed a jump away: {:?} vs {:?}",
        row(landed),
        row(&open_rest)
    );
    assert!(
        open_rest.text.left() > closed_rest.text.left() + px(100.),
        "the room moved the page right: {:?} -> {:?}",
        closed_rest.text,
        open_rest.text
    );
    // Closing: the same, backwards.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut frames = vec![one(cx)];
    assert_eq!(
        frames[0].text.left(),
        open_rest.text.left(),
        "the first frame has not moved"
    );
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let now = one(cx);
        in_step(&now, &format!("close {ms}"));
        assert!(
            now.text.left() <= frames.last().expect("a frame").text.left() + px(0.01),
            "the text column went back at {ms} ms: {:?}",
            now.text
        );
        assert!(
            row(&now) <= row(frames.last().expect("a frame")) + px(0.01),
            "the crumb row went back at {ms} ms: {:?}",
            now.title
        );
        assert!(
            now.path.left() <= frames.last().expect("a frame").path.left() + px(0.01),
            "the status path went back at {ms} ms: {:?}",
            now.path
        );
        frames.push(now);
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, (1440., 900.));
    let closed_again = one(cx);
    let landed = frames.last().expect("the last frame");
    for (name, at, rest) in [
        ("the text column", landed.text, closed_again.text),
        ("the status path", landed.path, closed_again.path),
    ] {
        assert!(
            (at.left() - rest.left()).abs() <= px(1.),
            "{name} landed a jump away: {at:?} vs {rest:?}"
        );
    }
    assert!(
        (row(landed) - row(&closed_again)).abs() <= px(1.),
        "the crumb row landed a jump away: {:?} vs {:?}",
        row(landed),
        row(&closed_again)
    );
    assert!(
        (closed_again.text.left() - closed_rest.text.left()).abs() <= px(0.5),
        "closed is closed: {:?} vs {:?}",
        closed_again.text,
        closed_rest.text
    );
}

/// Web QA 63 at both desktop widths QA used (1440 and 1000): the breadcrumb and the reader status
/// keep their own pixels on every frame of the sidebar's opening and closing.
#[gpui::test]
fn the_crumb_never_prints_over_the_status_on_any_frame(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        crumb_frames_keep_clear_of_the_status(cx, width);
    }
}

/// The bar's leading controls glide by the pane's own edge (the whole room, not the half a
/// centred page glides): the toggle never moves — it is one box at the design's inset, handed
/// between the bar and the sidebar's header — and the pair, the crumb and the title land exactly
/// where they already are, so nothing jumps on the landing frame.
#[gpui::test]
fn the_bar_glides_with_the_pane_and_hands_the_toggle_over_in_place(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    // The glide is the crumb row's: the folder's own width is a plan decision
    // that may fold as the room changes, so the title's left edge is not the
    // moving part alone.
    let one = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        let toggle = cx.update(|window, _| window.debug_bounds("sidebar-toggle"));
        let title = cx.update(|window, _| window.debug_bounds("top-bar-title"));
        let row = cx
            .debug_bounds("top-bar-crumb")
            .map(|b| b.left())
            .unwrap_or_else(|| title.expect("the title").left());
        (toggle.expect("the toggle"), row, title.expect("the title"))
    };
    let (closed_toggle, closed_row, closed_title) = one(cx);
    // Opening: the toggle stays at its one box; the crumb row glides right, and the landing is no step.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let (a_toggle, a_row, _) = one(cx);
    assert_eq!(
        a_row, closed_row,
        "the bar has not moved on the first frame"
    );
    assert_eq!(a_toggle, closed_toggle, "nor has the toggle");
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(75)));
    let (mid_toggle, mid_row, mid_title) = one(cx);
    assert_eq!(
        mid_title.size, closed_title.size,
        "the title does not re-wrap"
    );
    assert!(
        mid_row > closed_row + px(20.),
        "the bar glides with the room: {closed_row:?} -> {mid_row:?}"
    );
    assert_eq!(mid_toggle, closed_toggle, "the toggle stands still");
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(299)));
    let (_, almost_row, _) = one(cx);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(320)));
    let (open_toggle, open_row, _) = one(cx);
    assert!(
        (almost_row - open_row).abs() <= px(1.),
        "the bar lands where it already was: {almost_row:?} -> {open_row:?}"
    );
    assert!(
        (open_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle is handed over at the same pixel: {closed_toggle:?} -> {open_toggle:?}"
    );
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    // Closing: the same, the other way.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let (_, c_first_row, _) = one(cx);
    assert_eq!(
        c_first_row, open_row,
        "the bar has not moved on the first frame"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(299)));
    let (c_toggle, almost_row, _) = one(cx);
    assert!(
        (c_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle stands still through the close: {closed_toggle:?} -> {c_toggle:?}"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(320)));
    let (back_toggle, back_row, _) = one(cx);
    assert!(
        (almost_row - back_row).abs() <= px(1.),
        "the bar lands where it already was: {almost_row:?} -> {back_row:?}"
    );
    assert!(
        (back_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle keeps its box: {closed_toggle:?} -> {back_toggle:?}"
    );
    assert!(
        (back_row - closed_row).abs() <= px(1.),
        "closed is where it started: {closed_row:?} -> {back_row:?}"
    );
    crate::design::motion::freeze(None);
}

/// The owner's native close (6 Dec 2026): the sidebar's grey room stayed at full width while its
/// contents slid off and were clipped, the page's title and table printed on that grey, and the
/// page's bar (the pair and the title) slid into the traffic lights. Frame by frame at 1440 and
/// 1000, on the Pinned page and on a note, opening and closing in 16 ms steps:
/// - the panel's painted right edge is the drawer's edge: it moves with the move's progress, and
///   the panel's background is that box (not a surface left behind);
/// - the page's paper starts at or left of that edge and ends at the window's right (the freed
///   room is paper, never the window's grey);
/// - no item of the bar or the page paints left of the panel's edge, and every one of them stays
///   at or right of the traffic lights' inset, at rest collapsed too;
/// - the toggle sits at the lights' inset on every frame;
/// - the bar's title lands where it already painted: no step on the landing frame.
#[gpui::test]
fn the_sidebar_panel_and_the_page_move_as_one_surface(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        for pinned in [true, false] {
            sidebar_frames_keep_their_edge(cx, width, pinned);
        }
    }
}

/// QA 52 F4: Esc closes the phone's Connections sheet, the top layer, before it clears the note's
/// block selection underneath.
#[gpui::test]
fn escape_closes_the_phone_connections_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.reader.selected = Some("qa-52-block".into());
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "Esc closed the sheet"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader.selected.is_some(),
            "the selection underneath is the next layer, not this one"
        )
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.selected.is_none(), "then the selection clears")
    });
}

/// QA 54 F: Esc closes the Connections panel at 1440 too, where it takes the margin's place,
/// as the top layer before the note's block selection (the spec's "close (Esc)").
#[gpui::test]
fn escape_closes_the_connections_panel_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        w.reader.selected = Some("qa-54-block".into());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "the margin's place, not the sheet"
    );
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the panel is open"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(!w.gx.note_connections, "Esc closed the panel");
        assert!(
            w.reader.selected.is_some(),
            "the note's selection underneath is the next layer"
        );
    });
}

/// QA 54 G: Esc on the gutter's block menu closes it and deselects the block (the tan
/// selection stayed behind after the B2 fix).
#[gpui::test]
fn escape_on_the_block_menu_closes_it_and_deselects(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, _, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let block = ed.read_with(cx, |e, _| {
            let mut found = None;
            e.core.doc.for_each_block(|b| {
                if found.is_none() && b.kind.has_text() && !b.text.text.is_empty() {
                    found = Some(b.id);
                }
            });
            found.expect("a text block")
        });
        ed.update(cx, |e, cx| e.open_block_menu(block, false, cx));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.menu.is_some(), "the block menu is open");
        assert!(e.core.in_block_mode(), "and its block is selected");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.menu.is_none(), "Esc closed the menu");
        assert!(!e.core.in_block_mode(), "and deselected the block");
    });
}

/// Undo is a deliberate command: the Connections pill must show the restored note's graph as soon
/// as its save lands, not the discarded edit's count until the three-second debounce expires.
#[gpui::test]
fn undo_restores_the_connections_pill(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::Mode;
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nA note about B.\n"),
        ("C", "# C\n\nSee [[A]] and [[B]].\n"),
        ("D", "# D\n\nA note about D.\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    // Open C deterministically: `open_files` opens the first listed entry, and the listing
    // sorts by modified second, then id — C is first only while all four writes share a
    // second. A write descheduled across the boundary (parallel load) puts D first, and
    // the test then reads the wrong note for its "See " block: the parallel-only flake.
    let c = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "C")
            .map(|e| e.id.clone())
            .expect("note C")
    });
    ws.update_in(cx, |w, window, cx| w.open(&c, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    draw(cx, &ws, (1440., 900.));
    let before = ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0);

    // Type a new link into C, let the save and the debounce land, and see one more connection.
    let (block, len) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none() && b.text.text.contains("See ") {
                found = Some((b.id, b.text.text.len()));
            }
        });
        found.expect("the body block")
    });
    select_text(&ws, cx, block, len, len);
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    cx.simulate_keystrokes(" [[D]]");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let edited = ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0);
    assert!(
        edited > before,
        "the new link arrived: {before} -> {edited}"
    );

    // Undo, save, and read the pill before a fresh debounce could have run.
    cx.dispatch_action(crate::editor::keymap::Undo);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0),
        before,
        "undo restored the count on the save, not three seconds later"
    );
    cx.dispatch_action(crate::editor::keymap::Redo);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0),
        edited,
        "redo brings the count back on its save"
    );
}

/// The Links button is 26 high, shows the word "Links" with no counts, and marks its open
/// state as an inset outline; clicking it toggles the Connections panel.
#[gpui::test]
fn the_links_button_is_the_designs(cx: &mut TestAppContext) {
    // a note in Essays: the crumb is a folder's name, not a temporary library's long path
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let chip = cx
        .debug_bounds("tb-conn")
        .expect("the reader's Links button");
    assert!((f32::from(chip.size.height) - 26.).abs() <= 1., "{chip:?}");
    // glyph and word, whole: wider than the old bare glyph, and no count shapes anywhere
    assert!(
        cx.debug_bounds("tb-conn-label").is_some(),
        "the word Links is drawn"
    );
    assert!(f32::from(chip.size.width) > 60., "glyph and word: {chip:?}");
    assert!(cx.debug_bounds("tb-conn-count").is_none(), "no count shape");
    assert!(
        cx.debug_bounds("tb-conn-full").is_none(),
        "no count text shape"
    );
    assert!(cx.debug_bounds("tb-conn-open").is_none(), "closed");
    // clicking it toggles the panel, open outline and all
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the click opened Connections"
    );
    let chip = cx.debug_bounds("tb-conn").expect("the button while open");
    assert!((f32::from(chip.size.height) - 26.).abs() <= 1., "{chip:?}");
    assert!(
        cx.debug_bounds("tb-conn-open").is_some(),
        "the inset outline marks it open"
    );
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "a second click closes Connections"
    );
}

/// A temp library for the Links sweep: six main notes (short and long
/// titles, each linking 0, 9 and 120 stub notes by wikilink), opened by
/// path. Returns the window in the first note.
#[cfg(not(target_family = "wasm"))]
fn open_links_sweep_library(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut VisualTestContext,
    std::path::PathBuf,
) {
    crate::test_state::fresh(cx);
    let dir = delu_doc::test_dir::test_dir("delu-links-sweep");
    let filler = |i: usize| {
        format!(
            "Alpha{i} bravo{i} charlie{i} delta{i} echo{i} foxtrot{i} golf{i} hotel{i} india{i} juliet{i}."
        )
    };
    std::fs::create_dir_all(dir.join("Stubs")).expect("stubs dir");
    for i in 1..=120 {
        std::fs::write(
            dir.join(format!("Stubs/Stub{i}.md")),
            format!("# Stub{i}\n\n{}\n", filler(i)),
        )
        .expect("stub");
    }
    let long_title = "The parking quota keeps copying itself from city to city";
    for (folder, links) in [("Zero", 0usize), ("Nine", 9), ("Full", 120)] {
        std::fs::create_dir_all(dir.join(folder)).expect("main dir");
        let wikilinks: Vec<String> = (1..=links).map(|i| format!("[[Stub{i}]]")).collect();
        for title in ["Parking", long_title] {
            std::fs::write(
                dir.join(format!("{folder}/{title}.md")),
                format!(
                    "# {title}\n\n{} {}\n",
                    filler(900 + links),
                    wikilinks.join(" ")
                ),
            )
            .expect("main note");
        }
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(crate::shared_store::SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<crate::shared_store::SharedStore>()
            .add_folder(&dir)
            .expect("added");
    });
    let (ws, cx) = cx.add_window_view(crate::app::Workspace::new);
    cx.run_until_parked();
    open_links_sweep_note(&ws, cx, "Zero/Parking.md");
    (ws, cx, dir)
}

#[cfg(not(target_family = "wasm"))]
fn open_links_sweep_note(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut VisualTestContext,
    rel: &str,
) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
}

/// From 700 up, Links is whole (glyph and word, the dot as before) or the
/// glyph alone — never gone, never cut off (QA50, QA56; this replaced
/// the older "whole or not at all" contract, under which the button simply
/// vanished at 820 and a person could not open the links there). Swept over
/// every width 700..=1440, a short and a long title, 0/9/120 links, with
/// and without a status word.
#[gpui::test]
fn links_is_whole_or_the_glyph_never_gone_from_700_up(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_links_sweep_library(cx);
    let long_title = "The parking quota keeps copying itself from city to city";
    for (folder, seeded) in [("Zero", 0usize), ("Nine", 9), ("Full", 120)] {
        for title in ["Parking", long_title] {
            let rel = format!("{folder}/{title}.md");
            open_links_sweep_note(&ws, cx, &rel);
            let expected_all = ws.read_with(cx, |w, cx| w.gx_chip(cx).map(|(all, _)| all));
            assert!(
                expected_all.is_some_and(|all| all >= seeded),
                "{rel}: panel counts at least the seeded links (got {expected_all:?})"
            );
            for failed in [false, true] {
                ws.update(cx, |w, cx| {
                    let key = w.reader.note_key().expect("a note").to_owned();
                    if failed {
                        w.reader
                            .failures
                            .insert(key, "Delu could not read it".into());
                    } else {
                        w.reader.failures.clear();
                    }
                    cx.notify();
                });
                for width in (700..=1440).step_by(20) {
                    draw(cx, &ws, (width as f32, 1180.));
                    let chip = cx.debug_bounds("tb-conn").unwrap_or_else(|| {
                        panic!("Links present at {width} ({rel}, failed={failed})")
                    });
                    let whole = cx.debug_bounds("tb-conn-label").is_some();
                    let count = cx.debug_bounds("tb-conn-count");
                    if whole {
                        assert!(
                            f32::from(chip.size.width) > 55.,
                            "Links whole at {width} ({rel}, failed={failed}): {chip:?}"
                        );
                        assert!((f32::from(chip.size.height) - 26.).abs() <= 1., "{chip:?}");
                        assert!(
                            count.is_none(),
                            "no count is drawn, only the dot (slice D) at {width} ({rel}, failed={failed})"
                        );
                    } else {
                        assert!(
                            count.is_none(),
                            "no lone count at {width} ({rel}, failed={failed})"
                        );
                        assert!(
                            f32::from(chip.size.width) >= 28. && f32::from(chip.size.height) >= 28.,
                            "the glyph alone keeps a 28 px target at {width} ({rel}, failed={failed}): {chip:?}"
                        );
                    }
                }
            }
        }
    }
}

/// The margin has no schedule row at any width (Option A: the schedule's home is Settings
/// › Delu, with the palette commands; the margin returns to no panel background, no divider).
#[gpui::test]
fn the_margin_has_no_cadence_row_at_any_width(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (1024., 900.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("margin-cadence-header").is_none(),
            "no When it reads header at {w} px wide"
        );
        assert!(
            cx.debug_bounds("reader-mode").is_none(),
            "no cadence button at {w} px wide"
        );
    }
}

/// Rest 8: with questions off the schedule commands tick nothing and save nothing; the press
/// is answered with the way to turn questions on.
#[gpui::test]
fn the_schedule_commands_say_questions_are_off(cx: &mut TestAppContext) {
    use crate::delu_settings::Cadence;
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.questions_enabled = false, cx)
    });
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text(">Read", cx));
            cx.notify();
        })
    });
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("pal-cadence-now").is_none(), "no tick");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(|r| {
                    matches!(r, crate::delu_palette::Row::Command(c)
                        if crate::delu_palette::COMMANDS[*c].act
                            == crate::delu_palette::Act::CadenceOnAsk)
                })
                .expect("the command is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::Paragraph);
    assert!(cx.debug_bounds("toaster").is_some(), "it says why");
}

/// The palette commands set the schedule: each is saved like Settings does, the bridge
/// follows, a reload reads it back, and the current choice is ticked (a checked menu row's
/// mark, at the palette row's right).
#[gpui::test]
fn the_palette_cadence_commands_change_the_setting(cx: &mut TestAppContext) {
    use crate::delu_settings::Cadence;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let tick_y = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text(">Read", cx));
                cx.notify();
            })
        });
        draw(cx, &ws, (1440., 900.));
        let tick = cx
            .debug_bounds("pal-cadence-now")
            .expect("the current schedule choice is ticked");
        cx.update(|window, cx| ws.update(cx, |w, cx| w.close_search(window, cx)));
        f32::from(tick.origin.y)
    };
    // at the default, the tick sits on "Read after each paragraph"
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::Paragraph, cx)
    });
    let y_default = tick_y(cx);
    let run = |cx: &mut VisualTestContext, title: &str| {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text(title, cx));
                let ix = w
                    .palette_rows(cx)
                    .iter()
                    .position(|r| {
                        matches!(r, crate::delu_palette::Row::Command(c)
                            if crate::delu_palette::COMMANDS[*c].title == title)
                    })
                    .expect("the cadence command is listed");
                w.run_palette_row(ix, window, cx);
            })
        });
        cx.run_until_parked();
    };
    for (title, cadence, mode) in [
        (
            "Read only when I ask",
            Cadence::OnAsk,
            delu_ai::Mode::Manual,
        ),
        (
            "Read every 5 minutes",
            Cadence::FiveMinutes,
            delu_ai::Mode::Every5Min,
        ),
        (
            "Read after each paragraph",
            Cadence::Paragraph,
            delu_ai::Mode::AfterParagraph,
        ),
    ] {
        run(cx, title);
        ws.read_with(cx, |w, _| {
            assert_eq!(
                crate::settings::prefs().reader.cadence,
                cadence,
                "{title} saved the choice"
            );
            if let Some(b) = &w.reader.bridge {
                assert_eq!(b.mode(), mode, "{title}: the live bridge follows");
            }
        });
    }
    // a reload reads the saved choice back, and the tick moved with it
    run(cx, "Read only when I ask");
    crate::settings::load();
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::OnAsk);
    let y_ask = tick_y(cx);
    assert!(
        (y_ask - y_default).abs() > 20.,
        "the tick moved from the default row to Only when I ask: {y_default} -> {y_ask}"
    );
    // back to the default
    run(cx, "Read after each paragraph");
}

/// The status carries the schedule only off the default ("Delu · … · reads only when you
/// ask"), and the words fold to the counter rather than push the bar at 1024 or 390.
#[gpui::test]
fn the_status_names_only_a_non_default_schedule_and_fits_the_bar(cx: &mut TestAppContext) {
    use crate::delu_settings::Cadence;
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::Paragraph, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        !status.contains("reads only") && !status.contains("reads every"),
        "the default says nothing extra: {status}"
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx)
    });
    cx.run_until_parked();
    for (w, h) in [(1440., 900.), (1024., 900.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
        assert!(
            status.contains("reads only when you ask"),
            "the non-default choice rides the status at {w} px: {status}"
        );
        if cx.debug_bounds("top-bar").is_some() && cx.debug_bounds("reader-status").is_some() {
            assert_inside(cx, "top-bar", "reader-status");
        }
        if let Some(bar) = cx.debug_bounds("top-bar") {
            assert!(
                bar.right() <= px(w) + px(0.5),
                "the top bar fits the window at {w} px: {bar:?}"
            );
        }
    }
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::Paragraph, cx)
    });
}

/// The status bar keeps path, saved, words and format, and no longer repeats the reader's
/// state (the top bar's reader status says it once).
#[gpui::test]
fn the_status_bar_keeps_its_words_without_the_reader_state(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // the reader is live, so the top bar carries its status: the duplicate would show here too
    assert!(
        cx.debug_bounds("reader-status").is_some(),
        "the reader's status is in the top bar"
    );
    for slot in [
        "status-path",
        "status-saved",
        "status-words",
        "status-format",
    ] {
        assert!(cx.debug_bounds(slot).is_some(), "{slot} remains");
    }
}

/// QA 60 F3, the cached-region half: a cached view replays its prepaint and paint, hitboxes included,
/// with the element offset of the frame it recorded, and a slide's offset is not in its cache key (the
/// phone bars' bug, 9e402e09). A sidebar on its way in renders inline, so at 1100 x 800 with a finger
/// its rows answer where they paint through the slide, a tap mid-slide acts on the row under it, and
/// once the slide lands the row answers at its rest place.
#[gpui::test]
fn the_touch_sidebar_answers_where_it_paints_through_its_slide(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files: Vec<(String, String)> = (0..12)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1100., 800.));
    draw(cx, &ws, (1100., 800.));
    assert_eq!(
        crate::delu_mobile::metrics::current(),
        crate::delu_mobile::Layout::Docked,
        "the touch sidebar's width"
    );
    assert!(
        cx.debug_bounds("sb-settings").is_none(),
        "the sidebar starts hidden"
    );
    // the row the tap will take: a tree note that is not the open one (the fixed quick
    // rows sit at the head; the tree's own rows follow under "Notes")
    let (id, before) = ws.update(cx, |w, cx| {
        let single = w.store.shown_tops().len() <= 1;
        w.sync_sidebar_model(single);
        let id = w
            .sidebar_model
            .rows
            .iter()
            .find(|r| {
                !r.folder && r.hidden.is_none() && w.current.as_deref() != Some(r.id.as_str())
            })
            .map(|r| r.id.clone())
            .expect("another tree note");
        let before = w.current.clone();
        let _ = cx;
        (id, before)
    });
    let sel: &'static str = Box::leak(format!("tr-doc-{id}").into_boxed_str());
    // open it: the first frame of the move, then a frozen moment a fifth of the way in
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1100., 800.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(60)));
    draw(cx, &ws, (1100., 800.));
    let slide = crate::delu_mobile::metrics::slide();
    assert!(slide > 1., "the sidebar is on its way in: {slide}");
    assert!(
        ws.read_with(cx, |w, _| w.sidebar_progress.moving()),
        "the move is in flight"
    );
    let mid = cx
        .debug_bounds(sel)
        .expect("the row is drawn through the slide");
    assert!(
        mid.origin.x < px(0.),
        "the row is still partly off the left edge: {mid:?}"
    );
    // what is drawn is what answers: the row's visible part hits it
    let on_it = point(px(16.), mid.center().y);
    assert!(mid.contains(&on_it), "{mid:?} holds {on_it:?}");
    let hits = cx.update(|window, _| window.debug_hit(on_it));
    assert!(
        hits.iter().any(|h| h == sel),
        "{sel} answers where it paints mid-slide: {mid:?} hits {hits:?}"
    );
    // a point the row will cover once landed (its right part) is not the row yet
    let later = point(px(230.), mid.center().y);
    assert!(!mid.contains(&later), "{mid:?} does not hold {later:?} yet");
    let hits = cx.update(|window, _| window.debug_hit(later));
    assert!(
        !hits.iter().any(|h| h == sel),
        "{sel} answers at a place it does not paint mid-slide: hits {hits:?}"
    );
    // and the tap acts on the row under it, not on whatever used to be there
    cx.simulate_click(on_it, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1100., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id.clone()),
        "the tap opened {sel}, not the page under its old place"
    );
    assert_ne!(
        ws.read_with(cx, |w, _| w.current.clone()),
        before,
        "a different note than before the tap"
    );
    // the landing: the row at rest answers at its rest place, including the point above
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1100., 800.));
    draw(cx, &ws, (1100., 800.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0., "the move landed");
    assert!(!ws.read_with(cx, |w, _| w.sidebar_progress.moving()));
    let landed = cx.debug_bounds(sel).expect("the row at rest");
    assert!(
        landed.origin.x >= px(0.) && landed.origin.x > mid.origin.x + px(40.),
        "the row came in with the slide: {mid:?} -> {landed:?}"
    );
    for at in [landed.center(), later] {
        let hits = cx.update(|window, _| window.debug_hit(at));
        assert!(
            hits.iter().any(|h| h == sel),
            "{sel} answers at its rest place: {landed:?} hits {hits:?}"
        );
    }
    crate::design::motion::freeze(None);
}

/// The sidebar's pencil, touched for real with the drawer open: the new note opens with the
/// drawer closed, and the library gains exactly one note, at its first letter.
#[gpui::test]
fn the_sidebar_pencil_opens_a_new_note_with_the_drawer_closed(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, (390., 844.));
    let (before, old) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    let pencil = cx.debug_bounds("lib-new").expect("the drawer's New note");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    phone_touch(cx, 81, gpui::TouchPhase::Started, pencil.center());
    phone_touch(cx, 81, gpui::TouchPhase::Ended, pencil.center());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(300)));
    draw(cx, &ws, (390., 844.));
    let (after, opened, drawer) = ws.update(cx, |w, _| {
        (w.store.list().len(), w.current.clone(), w.mobile.drawer)
    });
    assert!(!drawer, "the pencil closes the drawer");
    assert_ne!(opened, old, "the note before it is left");
    assert_eq!(after, before, "no file for an empty page");
    let title = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|ed| ed.read(cx).core.doc.title.text.clone())
    });
    // Empty title text: the field paints the Untitled placeholder itself
    // (a placeholder stem must not become title text — see delu-doc
    // `full_title`; typing would prepend the typed title to it).
    assert_eq!(title.as_deref(), Some(""), "the new note's title is empty");
    cx.simulate_input("a");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 1,
        "exactly one note was added"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The Connections slot is stable (owner, 12 Dec 2026): with nothing to show, the phone bar
/// still draws it, and tapping it opens the panel's empty state.
#[gpui::test]
fn the_connections_slot_stays_with_no_connections(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let slot = cx
        .debug_bounds("phone-conn")
        .expect("the Links slot stays with no connections");
    assert!(
        (f32::from(slot.size.width) - 48.).abs() <= 1.
            && (f32::from(slot.size.height) - 48.).abs() <= 1.,
        "a 48 px slot: {slot:?}"
    );
    cx.simulate_click(slot.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the tap opened the empty Connections panel"
    );
}

/// The phone bar's Links button: the same action as the desktop's, icon only at this
/// width — a 48 px touch target with no count and no tension tile — and clicking it
/// toggles the Connections sheet.
#[gpui::test]
fn the_phone_links_button_toggles_connections(cx: &mut TestAppContext) {
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nSee [[A]].\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let btn = cx
        .debug_bounds("phone-conn")
        .expect("the phone's Links button on a connected note");
    assert!(
        (f32::from(btn.size.width) - 48.).abs() <= 1.
            && (f32::from(btn.size.height) - 48.).abs() <= 1.,
        "a 48 px touch target: {btn:?}"
    );
    assert!(
        !ws.read_with(cx, |w, _| w.gx.note_connections),
        "the sheet starts closed"
    );
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the click opened Connections"
    );
}

/// F6 (android sweep): on the phone, taps on the Connections sheet's header buttons
/// (Show in graph, Close) did nothing — the touch layer claimed the sheet's touches
/// before the buttons. A touch tap on Show in graph must open the Graph page.
#[gpui::test]
fn the_phone_sheet_graph_button_opens_the_graph(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nSee [[A]].\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let touch_tap = |cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(5),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
        }
    };
    let btn = cx
        .debug_bounds("phone-conn")
        .expect("the phone's Links button on a connected note");
    touch_tap(cx, btn.center());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "the tap opened Connections as the sheet"
    );
    let show = cx
        .debug_bounds("cx-show-in-graph")
        .expect("the sheet header's Show in graph button");
    touch_tap(cx, show.center());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            crate::app::View::Graph,
            "Show in graph opens the Graph page"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The quick rows are fixed navigation (the mockup's sidebar): Today (sun, no count)
/// and Inbox (tray, count) open their list pages in the main pane, like Pinned always
/// did. Opening either moves nothing in the sidebar: Pinned's and Graph's row tops
/// are pinned before and after, and the page lists every note (no cap, no "Show all").
#[gpui::test]
fn today_and_inbox_open_pages_and_never_move_pinned_or_graph(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..7)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    let last = ws.read_with(cx, |w, _| {
        let today = w.sidebar_model.quick[0].clone();
        assert_eq!(today.len(), 7, "all seven notes were edited today");
        assert_eq!(
            w.sidebar_model.quick[1].len(),
            7,
            "loose notes are the Inbox"
        );
        today
            .get(6)
            .and_then(|ix| w.entries.get(*ix))
            .map(|e| e.id.clone())
            .expect("a seventh Today note")
    });
    draw(cx, &ws, (1440., 900.));
    let pinned_y = cx
        .debug_bounds("dl-quick-Pinned")
        .expect("the Pinned row")
        .origin
        .y;
    let graph_y = cx
        .debug_bounds("dl-graph-row")
        .expect("the Graph row")
        .origin
        .y;
    macro_rules! still {
        ($what:expr) => {{
            assert_eq!(
                cx.debug_bounds("dl-quick-Pinned").expect("Pinned").origin.y,
                pinned_y,
                "Pinned did not move when {} opened",
                $what
            );
            assert_eq!(
                cx.debug_bounds("dl-graph-row").expect("Graph").origin.y,
                graph_y,
                "Graph did not move when {} opened",
                $what
            );
        }};
    }
    // Today opens its page in the main pane, listing all seven notes.
    let row = cx.debug_bounds("dl-quick-Today").expect("the Today row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Today));
    });
    assert!(cx.debug_bounds("today-heading").is_some(), "the Today page");
    assert!(
        cx.update(|window, _| window.debug_bounds(&format!("today-row-{last}")))
            .is_some(),
        "the seventh Today note is on its page, past any sidebar cap"
    );
    still!("Today");
    // Inbox opens its page the same way, sidebar rows unmoved.
    let row = cx.debug_bounds("dl-quick-Inbox").expect("the Inbox row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Inbox));
    });
    assert!(cx.debug_bounds("inbox-heading").is_some(), "the Inbox page");
    still!("Inbox");
    // A page row opens its note; Back returns to the Inbox page.
    let row = cx
        .update(|window, _| window.debug_bounds(&format!("inbox-row-{last}")))
        .expect("the seventh Inbox note's page row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(last.as_str()));
    });
    still!("a note from the Inbox page");
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Inbox),
            "Back returns to Inbox"
        );
    });
    still!("Back to Inbox");
}

/// The Inbox row is fixed navigation: it is there at zero notes too (the mockup shows
/// the row, with its count), and opens an empty Inbox page.
#[gpui::test]
fn the_inbox_row_is_there_at_zero_and_opens_its_page(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Alpha", "Beta"]
        .into_iter()
        .map(|n| (format!("Essays/{n}"), format!("# {n}\n\nWords.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.sidebar_model.quick[1].is_empty(), "nothing is unfiled")
    });
    let row = cx
        .debug_bounds("dl-quick-Inbox")
        .expect("the Inbox row at zero");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Inbox));
    });
    assert!(
        cx.debug_bounds("inbox-heading").is_some(),
        "the empty Inbox page"
    );
}

/// Pinned keeps its page — the sidebar row opens it, its note rows open notes, and
/// Back returns to it.
#[gpui::test]
fn the_pinned_page_still_opens_from_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update(cx, |w, cx| w.toggle_pin(&note, cx));
    draw(cx, &ws, (1440., 900.));
    let row = cx.debug_bounds("dl-quick-Pinned").expect("the Pinned row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Pinned));
    });
    assert!(
        cx.debug_bounds("pinned-heading").is_some(),
        "the Pinned page"
    );
    let note_row = cx
        .update(|window, _| window.debug_bounds(&format!("pinned-row-{note}")))
        .expect("the pinned note's row");
    cx.simulate_click(note_row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
    });
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Pinned),
            "Back returns to Pinned"
        )
    });
}

/// The sidebar's width handle belongs to a docked sidebar. In a narrower window there is no
/// sidebar beside the page, and its edge takes no press and draws no line.
#[gpui::test]
fn only_a_docked_sidebar_has_a_width_handle(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    // (900: under the 980 a docked window steps down at)
    for (width, docked) in [(1352., true), (900., false), (1352., true)] {
        draw(cx, &ws, (width, 800.));
        let edge = ws.update_in(cx, |w, window, _| {
            assert!(w.sidebar_open, "at {width} the sidebar is set open");
            w.sidebar_w(window)
        });
        let on_edge = point(px(edge + 1.), px(400.));
        cx.simulate_mouse_down(on_edge, gpui::MouseButton::Left, gpui::Modifiers::none());
        let dragging = ws.read_with(cx, |w, _| w.sidebar_drag);
        cx.simulate_mouse_up(on_edge, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(dragging, docked, "a press on the edge at {width}");
    }
}

/// A Markdown file opened where it is, outside the library, is shown as being there: the status
/// bar writes its own path and the top bar names its folder, not the library's.
#[gpui::test]
fn an_outside_file_is_shown_where_it_is(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let outside = delu_doc::test_dir::test_dir("delu-outside-place")
        .join("Elsewhere")
        .join("outside.md");
    std::fs::create_dir_all(outside.parent().expect("a folder")).expect("the folder");
    std::fs::write(&outside, "Words.\n").expect("a file outside");
    let local = ws.update(cx, |w, _| {
        let local = w.store.open_local(&outside).expect("opened");
        let rows = w.store.list();
        w.entries.set(rows);
        local
    });
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&local, window, cx)));
    cx.update(|window, _| window.activate_a11y_for_test());
    draw(cx, &ws, (1352., 800.));
    draw(cx, &ws, (1352., 800.));
    let shown = ws.read_with(cx, |w, _| {
        let file = w.store.file_path(&w.store.key(&local)).expect("the file");
        assert_eq!(w.status_path(), crate::ui::tilde(&file));
        assert_eq!(w.crumb_folder(), ("Elsewhere".to_string(), None));
        w.status_path()
    });
    let tree = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.value() == Some(shown.as_str())),
        "a screen reader reads the status bar's path"
    );
}

/// 24 Dec, on the phone: the footer showed the app's private path. Where a path means nothing
/// to a person, the note is its library's name and the file within it.
#[gpui::test]
fn a_phone_names_a_note_by_its_library_and_file(cx: &mut TestAppContext) {
    let (ws, cx, dir) = open_in_subfolder(cx);
    let library = dir
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    ws.read_with(cx, |w, _| {
        let id = w.current.as_deref().expect("the note is open");
        assert_eq!(
            w.shown_path(id, false),
            format!("{library}/Essays/Parking.md")
        );
        // a computer still reads the whole path
        let file = w.store.file_path(&w.store.key(id)).expect("the file");
        assert_eq!(w.shown_path(id, true), crate::ui::tilde(&file));
    });
}

/// 24 Dec, on the phone: row menus still offered Show in File Manager and Copy Path. Where a
/// path means nothing to a person, no row menu, shortcut or Settings row offers either.
#[gpui::test]
fn a_phone_offers_no_path_to_show_or_copy(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    cx.update(|_, cx| crate::shortcuts::init(cx));
    let (note, folder, top) = ws.read_with(cx, |w, _| {
        let note = w.current.clone().expect("the note is open");
        let folder = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.note.is_none())
            .map(|e| e.id.clone())
            .expect("the Essays folder");
        let top = crate::shared_store::top_row(&w.store.top_of(&note).expect("its library"));
        (note, folder, top)
    });
    // a note's menu, a folder's and the library's own, with what each offers on a computer
    let menus: [(&str, &[&str]); 3] = [
        (&note, &["rm-reveal", "rm-copy-path"]),
        (&folder, &["rm-reveal", "rm-copy-path"]),
        (&top, &["rm-reveal", "rm-copy-path"]),
    ];
    for phone in [false, true] {
        crate::local_folders::hide_paths_for_test(phone);
        for (row, offers) in &menus {
            ws.update(cx, |w, cx| {
                w.row_menu = Some(crate::app::RowMenu {
                    top: w.store.key(row).folder().to_string(),
                    id: (*row).to_string(),
                    pos: point(px(300.), px(100.)),
                    corner: gpui::Anchor::TopLeft,
                    sub: false,
                    batch: false,
                    from: None,
                });
                cx.notify();
            });
            draw(cx, &ws, (1200., 800.));
            for item in *offers {
                assert_eq!(
                    cx.debug_bounds(item).is_some(),
                    !phone,
                    "{item} in the menu of {row}, on a phone: {phone}"
                );
            }
        }
        ws.update(cx, |w, cx| {
            w.row_menu = None;
            cx.notify();
        });
        let listed = cx.update(|_, cx| {
            crate::shortcuts::rows(cx)
                .iter()
                .any(|(id, ..)| id.ends_with("::CopyPath"))
        });
        assert_eq!(listed, !phone, "Copy path in Settings, on a phone: {phone}");
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("kept".into())));
        cx.dispatch_action(crate::copy_path::CopyPath);
        cx.run_until_parked();
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(
            clipboard.as_deref() == Some("kept"),
            phone,
            "the shortcut, on a phone: {phone}"
        );
    }
    crate::local_folders::hide_paths_for_test(false);
}
