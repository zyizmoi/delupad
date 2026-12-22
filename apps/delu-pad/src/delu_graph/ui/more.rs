//! The Graph's own menu: how the canvas looks and when it tidies itself.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, Pixels, anchored, canvas, deferred, div, px};

use crate::app::{View, Workspace};
use crate::delu_theme::{Token, color as c};
use crate::design::focus::focusable;
use crate::design::{MenuItem, MenuSeparator, Popover, menu_w};
use crate::settings::Preferences;

use super::Mode;
use super::atoms::icon_btn;

/// The menu's state in the Graph's UI.
#[derive(Default)]
pub(crate) struct MoreUi {
    /// The menu is open, and where its button is.
    pub(crate) open: bool,
    pub(crate) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Tensions and its count while the bar has no room for them: the menu's first row. Set as
    /// the bar is drawn.
    pub(crate) tensions: Cell<Option<String>>,
}

/// One switch: its id, label, and how it is read and flipped.
type Row = (
    &'static str,
    &'static str,
    fn(&Preferences) -> bool,
    fn(&mut Preferences),
);

const ROWS: [Row; 4] = [
    (
        "gx-more-count",
        "Count in the top bar",
        |p| p.graph.show_count,
        |p| p.graph.show_count = !p.graph.show_count,
    ),
    (
        "gx-more-excerpts",
        "First lines when zoomed in",
        |p| p.graph.excerpts,
        |p| p.graph.excerpts = !p.graph.excerpts,
    ),
    (
        "gx-more-ideas",
        "Ideas in the Graph",
        |p| p.graph.idea_nodes,
        |p| p.graph.idea_nodes = !p.graph.idea_nodes,
    ),
    (
        "gx-more-battery",
        "Tidy on battery power",
        |p| p.graph.layout_on_battery,
        |p| p.graph.layout_on_battery = !p.graph.layout_on_battery,
    ),
];

impl Workspace {
    /// The bar's "more" button, `size` square.
    pub(crate) fn gx_more_button(&self, size: f32, cx: &mut Context<Self>) -> AnyElement {
        // Tensions on with its button in the menu: the dots are filled, so a narrowed graph never
        // looks like the whole one.
        let held = self.gx.mode == Mode::Tensions && self.gx_tensions_in_menu().is_some();
        let rec = self.gx.more.bounds.clone();
        let button = icon_btn("gx-more", "dots")
            .debug_selector(|| "gx-more".into())
            .role(gpui::Role::Button)
            .aria_label(if held {
                "Graph options, Tensions on"
            } else {
                "Graph options"
            })
            .relative()
            .flex_none()
            .size(px(size))
            .when(self.gx.more.open || held, |d| d.bg(c(Token::Paper3)))
            .when(held, |d| {
                d.child(div().absolute().debug_selector(|| "gx-more-on".into()))
            })
            .child(
                canvas(move |b, _, _| rec.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );
        // In the tab order; the menu gives the focus back here when it closes.
        focusable(button, 6.)
            .on_click(cx.listener(|w, _, _, cx| {
                w.gx.more.open = !w.gx.more.open;
                cx.notify();
            }))
            .into_any_element()
    }

    /// The count to show beside Tensions in the menu, when that is where it is.
    fn gx_tensions_in_menu(&self) -> Option<String> {
        let held = self.gx.more.tensions.take();
        self.gx.more.tensions.set(held.clone());
        held
    }

    /// The open menu, drawn over the page.
    pub(crate) fn gx_more_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (true, View::Graph, Some(b)) =
            (self.gx.more.open, self.view, self.gx.more.bounds.get())
        else {
            return None;
        };
        let close = |w: &mut Self, cx: &mut Context<Self>| {
            w.gx.more.open = false;
            cx.notify();
        };
        let prefs = crate::settings::prefs();
        let mut menu = Popover::new("gx-more-menu")
            .menu()
            .w(px(menu_w::MD))
            .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
            .keyboard(crate::docmenu::on_ws(cx, close));
        if let Some(count) = self.gx_tensions_in_menu() {
            let on = self.gx.mode == Mode::Tensions;
            menu = menu
                .child(
                    MenuItem::new("gx-more-tens")
                        .debug_selector(|| "gx-more-tens".into())
                        .label(format!("Tensions {count}"))
                        .checked(on)
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.gx.more.open = false;
                            w.gx.card = 0;
                            w.gx_set_mode(if on { Mode::Graph } else { Mode::Tensions }, cx);
                        })),
                )
                .child(MenuSeparator::new());
        }
        for (id, label, on, flip) in ROWS {
            menu = menu.child(
                MenuItem::new(id)
                    .debug_selector(move || id.to_owned())
                    .label(label)
                    .switch(on(&prefs))
                    .on_click(cx.listener(move |w, _, _, cx| w.set_pref(flip, cx))),
            );
        }
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
        Some(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
