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
