//! A region of the window as a view that follows the Workspace.
//!
//! The view holds a weak handle to the Workspace and a builder: a plain function that makes the
//! region's elements from the Workspace's state, as `MarginView` does. It observes the Workspace,
//! so it renders again whenever the Workspace notifies, and not when a child view does.

use gpui::{
    AnyElement, Context, Entity, IntoElement, Render, Subscription, WeakEntity, Window, div,
};

use crate::app::Workspace;

/// Builds a region's elements; runs inside the Workspace's context so `cx.listener` binds to it.
pub(crate) type Build = fn(&mut Workspace, &mut Window, &mut Context<Workspace>) -> AnyElement;

macro_rules! region_view {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        pub(crate) struct $name {
            ws: WeakEntity<Workspace>,
            build: Build,
            _follow: Subscription,
        }

        impl $name {
            pub(crate) fn new(ws: &Entity<Workspace>, build: Build, cx: &mut Context<Self>) -> Self {
                Self {
                    ws: ws.downgrade(),
                    build,
                    _follow: cx.observe(ws, |_, _, cx| cx.notify()),
                }
            }
        }

        impl Render for $name {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let build = self.build;
                match self.ws.upgrade() {
                    Some(ws) => ws.update(cx, |w, wcx| build(w, window, wcx)),
                    None => div().into_any_element(),
                }
            }
        }
    };
}

pub(crate) use region_view;

region_view!(
    /// The library sidebar.
    Sidebar
);
region_view!(
    /// The sidebar at touch density (the Expanded layout, a window between 840 and 1324 px).
    TouchSidebar
);
region_view!(
    /// The document's top bar.
    TopBar
);
region_view!(
    /// The status bar: path, saved state, Delu's state, word count.
    StatusBar
);
region_view!(
    /// A folder's page (header, cards or rows): the largest thing behind the sidebar. A sidebar
    /// hover or a palette key no longer lays it out and paints it again.
    FolderView
);
region_view!(
    /// The palette (and search): rows come from the Workspace's memo, keyed by query and library
    /// generation. A key in its field, a hover and a selection step notify this view only
    /// (`Workspace::notify_palette`), so the sidebar, the editor and the bars stay as drawn.
    Palette
);
region_view!(
    /// The phone's home screen, the library. Its notes list scrolls itself (`List` notifies the
    /// view that built it), so a scroll step no longer renders the Workspace's other regions.
    MobileLibrary
);
region_view!(
    /// The phone's dock (search, the notes pill, Check me). A note's scroll or a blink renders
    /// the editor, and the dock replays; it follows the Workspace for its counts and voice state.
    PhoneDock
);
region_view!(
    /// The phone's top bar: the library toggle, the folder's name and the Graph chip. A scroll
    /// or a blink replays it; it follows the Workspace for the place and the note count.
    PhoneTopBar
);
