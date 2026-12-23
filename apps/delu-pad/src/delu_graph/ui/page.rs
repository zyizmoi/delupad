//! The Graph page as cached views.
//!
//! A pan or zoom notifies the canvas only. GPUI dirties the notified view and its ancestors, so the Workspace root
//! renders on every drag step, and nothing else on the page may: the top bar, the chips, the overlays, the side
//! panel and the status strip are views of their own, embedded with `.cached(..)` (Zed's pane and dock pattern,
//! `zed:crates/workspace/src/pane_group.rs:534`). Each follows the Workspace through `cx.observe`, so it renders again
//! when the Workspace notifies and not when the canvas does. The canvas itself is cached too: it pulls its input from
//! the Workspace when it renders, instead of being handed it on every draw ([Workspace::gx_input]).
//!
//! The camera-dependent overlays (the zoom badge) are drawn by the canvas. What the strip shows of the last frame (the
//! hairball guard) reaches it through [Out::Guard], so a pan renders the strip only when that changes.

use gpui::{
    AnyElement, AnyView, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StyleRefinement, Styled as _, Subscription, WeakEntity, Window, div, px,
};

use crate::app::Workspace;
use crate::shell::region::Build;

crate::shell::region::region_view!(
    /// The Graph's top bar: breadcrumb, find, layout, Tensions chip.
    GxTop
);
crate::shell::region::region_view!(
    /// The relation chips and "Only tensions".
    GxChips
);
crate::shell::region::region_view!(
    /// The zoom buttons, the loose-notes pill, the peek card, the notice and the first-open card, over the canvas.
    GxOverlay
);
crate::shell::region::region_view!(
    /// The side panel of the selected note, or the loose notes list.
    GxSide
);
crate::shell::region::region_view!(
    /// The status strip under the canvas.
    GxStrip
);

/// The page's views, made when first drawn.
#[derive(Default)]
pub(crate) struct PageViews {
    top: Option<Entity<GxTop>>,
    chips: Option<Entity<GxChips>>,
    overlay: Option<Entity<GxOverlay>>,
    side: Option<Entity<GxSide>>,
    strip: Option<Entity<GxStrip>>,
    /// The first chip the row shows: chips past the ones that fit whole wait
    /// behind "More", which pages this forward (and wraps to the first).
    pub(super) chips_from: usize,
}

impl PageViews {
    /// The peek card changed: only the overlay draws it. False when there is no overlay yet.
    pub(crate) fn notify_overlay(&self, cx: &mut gpui::App) -> bool {
        self.overlay.as_ref().is_some_and(|o| {
            o.update(cx, |_, cx| cx.notify());
            true
        })
    }

    /// The hairball guard changed: only the strip reads it. False when there is no strip yet.
    pub(crate) fn notify_strip(&self, cx: &mut gpui::App) -> bool {
        self.strip.as_ref().is_some_and(|o| {
            o.update(cx, |_, cx| cx.notify());
            true
        })
    }
}

/// Row heights. A cached view needs a definite size, so the slot (here) and the row drawn inside it (graph_view.rs)
/// take the height from these same functions, and a row is always as tall as its tallest pill plus its padding. The
/// touch layouts (every class but Wide: a phone, a tablet, a desktop window or a browser zoomed down to one) have
/// the 36 px pills and the 48 px bar; Wide has the 24 and 28 px ones.
pub(super) fn top_h(_touch: bool) -> f32 {
    crate::shell::chrome::bar_h()
}
/// A relation chip, and "Only tensions" beside it.
pub(super) fn chip_h(touch: bool) -> f32 {
    if touch { 36. } else { 24. }
}
/// The chips row: the chip and 6 px of air above and below it.
pub(super) fn chips_h(touch: bool) -> f32 {
    chip_h(touch) + 12.
}
/// The notice strip over the canvas: the button in it, and the strip itself.
pub(super) fn notice_btn_h(touch: bool) -> f32 {
    if touch { 32. } else { 24. }
}
pub(super) fn notice_h(touch: bool) -> f32 {
    notice_btn_h(touch) + 12.
}
pub(super) const STRIP_H: f32 = 28.;

impl Workspace {
    pub(crate) fn gx_cached_top(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let touch = self.gx_touch();
        let ws = cx.entity();
        let v = self
            .gx
            .page
            .top
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    GxTop::new(
                        &ws,
                        |w, window, cx| {
                            let tens = w.gx_counts(cx);
                            let f = w.gx_find_ensure(window, cx);
                            let on = f.read(cx).is_focused(window);
                            let pane = crate::delu_mobile::pane_width(
                                crate::delu_mobile::metrics::current(),
                                f32::from(crate::window_frame::content(window).size.width),
                                w.sidebar_open,
                                w.sidebar_w(window),
                            );
                            w.gx_top_bar(tens, on, pane, window, cx).into_any_element()
                        },
                        cx,
                    )
                })
            })
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w_full()
                    .h(px(top_h(touch)))
                    .flex_none(),
            )
            .into_any_element()
    }

    pub(crate) fn gx_cached_chips(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let touch = self.gx_touch();
        let ws = cx.entity();
        let v = self
            .gx
            .page
            .chips
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    GxChips::new(
                        &ws,
                        |w, window, cx| {
                            let ready = w.graph.read(cx).status().notes >= 2;
                            let pane = crate::delu_mobile::pane_width(
                                crate::delu_mobile::metrics::current(),
                                f32::from(crate::window_frame::content(window).size.width),
                                w.sidebar_open,
                                w.sidebar_w(window),
                            );
                            let side_open = !w.gx_drawer()
                                && w.gx.scene.as_ref().is_some_and(|s| w.gx_has_side(s));
                            let pane = if side_open {
                                pane - w.gx_side_w(window)
                            } else {
                                pane
                            };
                            w.gx_filter_row(ready, pane, window, cx).into_any_element()
                        },
                        cx,
                    )
                })
            })
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w_full()
                    .h(px(chips_h(touch)))
                    .flex_none(),
            )
            .into_any_element()
    }

    pub(crate) fn gx_cached_strip(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        // The slot is as tall as the row it holds, the bottom inset included (graph_view.rs
        // `gx_status`), or the row would be clipped under the gesture bar.
        let safe_bottom = if crate::delu_mobile::touch_targets() {
            crate::delu_mobile::insets::under_page()
        } else {
            0.
        };
        let v = self
            .gx
            .page
            .strip
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    GxStrip::new(
                        &ws,
                        |w, window, cx| {
                            let scene = w.gx.scene.clone();
                            let pane = crate::delu_mobile::pane_width(
                                crate::delu_mobile::metrics::current(),
                                f32::from(crate::window_frame::content(window).size.width),
                                w.sidebar_open,
                                w.sidebar_w(window),
                            );
                            w.gx_status(scene.as_deref(), pane, cx).into_any_element()
                        },
                        cx,
                    )
                })
            })
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w_full()
                    .h(px(STRIP_H + safe_bottom))
                    .flex_none(),
            )
            .into_any_element()
    }

    /// The overlays on the canvas, a cached view the size of its host. It has no hitbox of its own, so the canvas
    /// under it keeps the pointer.
    pub(crate) fn gx_cached_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .gx
            .page
            .overlay
            .get_or_insert_with(|| cx.new(|cx| GxOverlay::new(&ws, overlay_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().absolute().inset_0())
            .into_any_element()
    }

    /// The side panel (wide layouts), cached; phones and drawers draw it inline, over a scrim.
    pub(crate) fn gx_cached_side(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .gx
            .page
            .side
            .get_or_insert_with(|| cx.new(|cx| GxSide::new(&ws, side_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w(px(self.gx_side_w(window)))
                    .h_full()
                    .flex_none(),
            )
            .into_any_element()
    }

    /// Whether the side panel (or the loose list in its place) has anything to show on a wide layout.
    pub(crate) fn gx_has_side(&self, scene: &super::scene::Scene) -> bool {
        self.gx.loose_open
            || self
                .gx
                .selected
                .as_ref()
                .is_some_and(|p| scene.by_path.contains_key(p))
    }
}

fn overlay_build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Some(scene) = w.gx.scene.clone() else {
        return div().into_any_element();
    };
    let notes = w.graph.read(cx).status().notes;
    // Tab takes these as drawn: what is at the top of the canvas first. The peek card is last, and
    // so lies over the others.
    div()
        .size_full()
        // the welcome card stands under the strip, however many lines the strip's words take
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .flex()
                .flex_col()
                .children(w.gx_notice(cx))
                .children(w.gx_onboarding(notes, cx)),
        )
        .children(w.gx_overlays(&scene, cx))
        .children(w.gx_peek(&scene, window, cx))
        .relative()
        .into_any_element()
}

fn side_build(w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let Some(scene) = w.gx.scene.clone() else {
        return div().into_any_element();
    };
    if w.gx.loose_open {
        return w.gx_loose_panel(&scene, window, cx);
    }
    match w
        .gx
        .selected
        .clone()
        .filter(|p| scene.by_path.contains_key(p))
    {
        Some(p) => w.gx_side(&p, window, cx),
        None => div().into_any_element(),
    }
}
