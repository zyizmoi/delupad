//! Debug-build draws of the Graph's own builders: GPUI debug-asserts (one `.hover()` per element)
//! fire only in debug builds, which the web build is not. See `crate::app::render_tests`.

use super::atoms::{btn, btn_primary, icon_btn};
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use gpui::{Context, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div, px};

struct Atoms;
impl Render for Atoms {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(btn("a", "Show tensions"))
            .child(btn_primary("b", "Got it"))
            .child(icon_btn("c", "dl-x"))
    }
}

#[gpui::test]
fn graph_atoms_draw(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let _ = cx;
    });
    let (_, cx) = cx.add_window_view(|_, _| Atoms);
    cx.run_until_parked();
}

/// A view that shows the Workspace's first-open card (>= 12 notes), which the empty test library
/// never reaches through `gx_view`.
struct Onboarding(gpui::Entity<Workspace>);
impl Render for Onboarding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self
            .0
            .update(cx, |w, cx| w.gx_onboarding(40, cx))
            .map(IntoElement::into_any_element);
        div().relative().w(px(1000.)).h(px(700.)).children(card)
    }
}

#[gpui::test]
fn graph_onboarding_draws(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let ws = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Onboarding(ws));
    cx.run_until_parked();
}

/// The loose-notes row and list, which the empty test library never reaches through `gx_view`.
struct Loose(gpui::Entity<Workspace>);
impl Render for Loose {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use delu_graph::{GraphData, NoteKey};
        let mut g = GraphData::default();
        for i in 0..40 {
            g.add_note(
                NoteKey::new(format!("Journal/n{i}.md")).unwrap(),
                format!("Note {i}"),
                3,
                i,
                false,
            );
        }
        let scene = super::scene::Scene::build(
            &g,
            &super::scene::cards_of(&g),
            &[],
            &[],
            |_| None,
            &std::collections::HashMap::new(),
        );
        let (row, panel) = self.0.update(cx, |w, cx| {
            (
                w.gx_loose_row(&scene, cx),
                w.gx_loose_panel(&scene, window, cx),
            )
        });
        div()
            .relative()
            .w(px(1200.))
            .h(px(700.))
            .child(row)
            .child(panel)
    }
}

#[gpui::test]
fn graph_loose_row_and_list_draw(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let ws = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Loose(ws));
    cx.run_until_parked();
}

/// Every pill lies inside its row (the bug: a row of a fixed height holding pills taller than it, in the touch
/// layouts a narrow window or a zoomed browser falls into). The Graph page's top bar, chip row and notice, and the
/// app's top bar and status bar, at five window widths and the three text sizes.
#[gpui::test]
fn pills_lie_inside_their_rows(cx: &mut TestAppContext) {
    use gpui::{Bounds, Pixels, size};
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let ws = ws.clone();
    ws.update(cx, |w, cx| {
        w.gx.notice_dismissed = false;
        w.gx_open(super::Mode::Graph, cx);
    });
    let inside = |pill: Bounds<Pixels>, row: Bounds<Pixels>| {
        let e = 0.01;
        f32::from(pill.top()) >= f32::from(row.top()) - e
            // the row's bottom hairline is not room for a pill
            && f32::from(pill.bottom()) <= f32::from(row.bottom()) - 1. + e
    };
    for text in ["small", "", "large"] {
        let mut p = crate::settings::prefs();
        p.ui_font = text.into();
        crate::settings::set_prefs_for_test(p);
        for (w, h) in [
            (390., 844.),
            (660., 900.),
            (768., 1000.),
            (1000., 800.),
            (1382., 900.),
        ] {
            cx.simulate_resize(size(px(w), px(h)));
            for _ in 0..3 {
                ws.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            }
            let at = format!("{w}x{h}, text '{text}'");
            let mut pair = |row: &'static str, pills: &[&'static str], must: bool| {
                let r = cx.debug_bounds(row);
                if r.is_none() {
                    assert!(!must, "{row} drawn, {at}");
                    return;
                }
                let r = r.unwrap();
                // a row is as wide as its slot, never as its content: the chips page
                // behind "More", the title does not push
                assert!(
                    f32::from(r.right()) <= w + 0.5,
                    "{row} {r:?} is no wider than the window, {at}"
                );
                for id in pills {
                    // a pill is drawn when its row is (the Proposed pill needs proposals,
                    // and a relation chip that does not fit whole waits behind "More")
                    let Some(b) = cx.debug_bounds(id) else {
                        assert!(
                            !must
                                || id.ends_with("props")
                                || (id.starts_with("gx-chip-") && !id.ends_with("only")),
                            "{id} drawn, {at}"
                        );
                        continue;
                    };
                    assert!(inside(b, r), "{id} {b:?} lies inside {row} {r:?}, {at}");
                }
            };
            // the phone (under 600) keeps its view switch in the filters sheet, not the bar.
            // Where the whole bar does not fit, Tensions is a row of the three-dot menu
            // (DESIGN.md §11): at 660 everywhere, and at 768 where the Mac's window buttons
            // take their room at the bar's left
            let lights = crate::design::chrome::Host::current().lights_drawn();
            let roomy = w >= if lights { 1000. } else { 768. };
            pair("gx-top", &["gx-layout", "gx-more"], w >= 600.);
            pair("gx-top", &["gx-pill-tb-tens", "gx-pill-tb-props"], roomy);
            pair(
                "gx-chips-row",
                &[
                    "gx-chip-1",
                    "gx-chip-2",
                    "gx-chip-3",
                    "gx-chip-4",
                    "gx-chip-5",
                    "gx-chip-6",
                    "gx-chip-7",
                    "gx-chip-8",
                ],
                w >= 600.,
            );
            pair("region-top-bar", &["top-bar-title"], false);
            pair("region-status-bar", &[], false);
            pair("gx-strip", &[], false);
            assert_eq!(
                cx.debug_bounds("gx-pill-tb-tens").is_some(),
                roomy,
                "Tensions on the bar, {at}"
            );
        }
    }
}

/// The notice strip, which the empty test library never reaches through the overlay: its button lies inside it and
/// its line never wraps taller than it, at every width, in a touch and in a wide layout.
struct Notice(gpui::Entity<Workspace>);
impl Render for Notice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.0.update(cx, |w, cx| w.gx_notice(cx));
        div().relative().size_full().children(n)
    }
}

#[gpui::test]
fn notice_button_lies_inside_its_strip(cx: &mut TestAppContext) {
    use gpui::size;
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let ws = ws.clone();
    // The strip speaks once the files are known to be missing.
    ws.update(cx, |w, cx| w.similar_check(cx));
    cx.run_until_parked();
    let (_, cx) = cx.add_window_view(move |_, _| Notice(ws));
    for (w, h) in [(390., 844.), (768., 1000.), (1000., 800.), (1382., 900.)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let row = cx.debug_bounds("gx-notice").expect("notice drawn");
        let btn = cx.debug_bounds("gx-notice-btn").expect("button drawn");
        let at = format!("{w}x{h}");
        assert!(
            btn.top() >= row.top() && btn.bottom() <= row.bottom() - px(1.),
            "{at}: {btn:?} in {row:?}"
        );
        assert!(
            btn.right() <= row.right(),
            "{at}: the button is not pushed out of the strip"
        );
    }
}

/// A window showing the phone filter sheet alone, over a small scene with tags.
struct Sheet(gpui::Entity<Workspace>);
impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use delu_graph::{Edge, EdgeId, EdgeType, GraphData, NoteKey, Origin};
        let sheet = self.0.update(cx, |w, cx| {
            let mut g = GraphData::default();
            let keys: Vec<NoteKey> = ["cities/a.md", "cities/b.md", "home/c.md"]
                .into_iter()
                .map(|p| NoteKey::new(p).unwrap())
                .collect();
            let ids: Vec<_> = keys
                .iter()
                .enumerate()
                .map(|(i, k)| g.add_note(k.clone(), format!("Note {i}"), 3, i as u64, false))
                .collect();
            let cities = g.tag_node("cities");
            g.add_edge(Edge::new(
                EdgeType::Tagged,
                ids[0],
                cities,
                Origin::Authored,
                EdgeId::derive(EdgeType::Tagged, "a", "cities", ""),
            ));
            g.add_edge(Edge::new(
                EdgeType::Tagged,
                ids[1],
                cities,
                Origin::Authored,
                EdgeId::derive(EdgeType::Tagged, "b", "cities", ""),
            ));
            let today = super::scope::today();
            let days: std::collections::HashMap<NoteKey, u32> =
                [(keys[0].clone(), today), (keys[1].clone(), 1)]
                    .into_iter()
                    .collect();
            let scene = super::scene::Scene::build(
                &g,
                &super::scene::cards_of(&g),
                &[],
                &[],
                |_| None,
                &days,
            );
            w.gx.scene = Some(std::rc::Rc::new(scene));
            w.gx.scope.scope = super::scope::Scope::All;
            w.gx.sheet_scope = None;
            w.gx_filter_sheet(true, cx)
        });
        div().relative().w(px(390.)).h(px(844.)).child(sheet)
    }
}

#[gpui::test]
fn the_phone_graph_sheet_lists_the_scopes(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let ws2 = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Sheet(ws2));
    cx.run_until_parked();
    for probe in [
        "sheet-scope-all",
        "sheet-scope-folder",
        "sheet-scope-tag",
        "sheet-scope-edited",
    ] {
        assert!(cx.debug_bounds(probe).is_some(), "{probe} in the sheet");
    }
    // The sheet's data is live: the scene's tag and today's edit day are there,
    // and the scope rules themselves are unit-tested in `scope`.
    let (tags, note) = ws.read_with(cx, |w, _| {
        (
            w.gx.scene
                .as_ref()
                .and_then(|s| s.tag_notes.get("cities").map(Vec::len)),
            w.gx_scope_line(),
        )
    });
    assert_eq!(tags, Some(2));
    assert_eq!(note, None, "All notes say nothing in the strip");
}

/// The chip row on its own, at a pane narrow enough that not every chip fits.
struct Chips(gpui::Entity<Workspace>);
impl Render for Chips {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = self
            .0
            .update(cx, |w, cx| w.gx_filter_row(true, 560., window, cx));
        div().relative().w(px(560.)).h(px(36.)).child(row)
    }
}

#[gpui::test]
fn a_chip_row_that_overflows_shows_whole_chips_and_more(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    let chips = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Chips(chips));
    cx.run_until_parked();
    let more = cx
        .debug_bounds("gx-chip-more")
        .expect("visible labelled pill");
    let row = cx.debug_bounds("gx-chips-row").expect("chip row");
    assert!(more.right() <= row.right() + gpui::px(0.5));
    assert!(
        more.size.width > gpui::px(36.),
        "the pill carries its \"More\" label, not a bare chevron: {more:?}"
    );
    // Every shown chip is whole: inside the row and clear of "More".
    for (i, name) in [
        "gx-chip-1",
        "gx-chip-2",
        "gx-chip-3",
        "gx-chip-4",
        "gx-chip-5",
        "gx-chip-6",
        "gx-chip-7",
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(chip) = cx.debug_bounds(name) {
            assert!(
                chip.right() <= more.left() && chip.right() <= row.right(),
                "chip {} whole inside the row: {chip:?}",
                i + 1
            );
        }
    }
    assert!(
        cx.debug_bounds("gx-chip-7").is_none(),
        "the chips that do not fit wait behind More"
    );
    assert!(
        cx.debug_bounds("gx-chip-8").is_none(),
        "Tags counts nothing here, so it has no chip"
    );
    // Paging forward drops the first chip from the row.
    ws.update(cx, |w, cx| {
        w.gx.page.chips_from = 6;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("gx-chip-1").is_none(),
        "More paged past the first chip"
    );
    assert!(
        cx.debug_bounds("gx-chip-7").is_some(),
        "the last chip is whole in the paged row"
    );
}

/// The same text shaped in two colours keeps two cache entries: GPUI bakes the
/// run colour into the line, so reusing the first would paint every later
/// colour in the first ink.
struct ShapeProbe(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

impl Render for ShapeProbe {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use crate::delu_theme::Token;
        let a = super::paint::shape(
            "Parking",
            12.,
            400.,
            false,
            crate::delu_theme::color(Token::Ink2),
            window,
        );
        let b = super::paint::shape(
            "Parking",
            12.,
            400.,
            false,
            crate::delu_theme::color(Token::Ink3),
            window,
        );
        self.0.borrow_mut().push(format!("{a:?}"));
        self.0.borrow_mut().push(format!("{b:?}"));
        div()
    }
}

#[gpui::test]
fn shaping_one_text_in_two_colours_caches_both(cx: &mut TestAppContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        let _ = cx;
    });
    let shaped = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (_view, cx) = cx.add_window_view(|_, _| ShapeProbe(shaped.clone()));
    cx.run_until_parked();
    let got = shaped.borrow();
    assert!(got.len() >= 2, "both shapes ran: {}", got.len());
    assert_ne!(got[0], got[1], "each colour shaped its own line");
}
