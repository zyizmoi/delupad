//! The lines page: a held note with its connected notes beside it. A stub until the page lands.

use gpui::{AnyElement, Context, IntoElement as _, ScrollHandle, Window, div, point, px};

use crate::app::{View, Workspace};
use crate::nav_history::Pos;
use crate::store::EntryKey;

/// The page as it stands; dropped when it is left.
pub(crate) struct Page {
    pub(crate) held: EntryKey,
    pub(crate) scroll: ScrollHandle,
    /// The kinds switched off, a bit each.
    pub(crate) off: u16,
}

impl Workspace {
    /// Shows the lines page of the note `held`: a place of its own in the history.
    pub(crate) fn lines_open(&mut self, held: &EntryKey, cx: &mut Context<Self>) {
        // from one such page to another, `show_view` sees no view change to capture
        if self.view == View::Lines {
            self.nav_capture(cx);
        }
        // a phone's drawer, where the sidebar's menu is, never stays over the page
        if self.mobile.drawer {
            self.mobile.drawer = false;
            self.mobile.notify_layer(cx);
        }
        self.lines = Some(Page {
            held: held.clone(),
            scroll: ScrollHandle::new(),
            off: 0,
        });
        self.show_view(View::Lines, cx);
    }

    pub(crate) fn lines_view(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        div().into_any_element()
    }

    /// Where the page was left, for its history entry.
    pub(crate) fn lines_pos(&self) -> Option<Pos> {
        self.lines.as_ref().map(|p| Pos::Lines {
            scroll: f32::from(p.scroll.offset().y),
            off: p.off,
        })
    }

    /// The page as it was left.
    pub(crate) fn lines_restore(&mut self, scroll: f32, off: u16, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.lines {
            page.off = off;
            page.scroll.set_offset(point(px(0.), px(scroll)));
            cx.notify();
        }
    }
}
