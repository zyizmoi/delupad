//! The Graph's own menu: how the canvas looks and when it tidies itself
//! (docs/spec/specs/ai-connections.md §10.2; these switches were on a Settings page).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, Pixels, anchored, canvas, deferred, px};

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
    /// The narrowest bar has no room for its Table toggle beside this button: the menu has it.
    pub(crate) table_here: Cell<bool>,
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
        let rec = self.gx.more.bounds.clone();
        let button = icon_btn("gx-more", "dots")
            .debug_selector(|| "gx-more".into())
            .role(gpui::Role::Button)
            .aria_label("Graph options")
            .relative()
            .flex_none()
            .size(px(size))
            .when(self.gx.more.open, |d| d.bg(c(Token::Paper3)))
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
        if self.gx.more.table_here.get() {
            let table = self.gx.mode == Mode::Table;
            menu = menu
                .child(
                    MenuItem::new("gx-more-table")
                        .debug_selector(|| "gx-more-table".into())
                        .label("Show as table")
                        .checked(table)
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.gx.more.open = false;
                            w.gx_set_mode(if table { Mode::Graph } else { Mode::Table }, cx);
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
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
