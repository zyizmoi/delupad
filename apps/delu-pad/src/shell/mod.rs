//! The shell frame: the window's regions as views of their own.
//!
//! GPUI dirties a view and all its ancestors on `notify`, so the Workspace root renders on every
//! frame of every interaction. What can be avoided is rendering the *regions* under it: a region
//! embedded with `.cached(..)` replays last frame's prepaint and paint unless it was itself
//! notified (`vendor/zed/crates/gpui/src/view.rs`). Zed's workspace does the same for its panes,
//! docks and status bar (`zed:crates/workspace/src/pane_group.rs:534`, `dock.rs:1352`). Here the
//! sidebar, the top bar and the status bar are such views ([`region`]); each calls today's
//! builder on the Workspace and follows the Workspace through `cx.observe`, which fires when the
//! Workspace itself notifies and not when a child (the editor's caret blink, the Graph's pan)
//! does. See docs/architecture/perf-shell-plan.md.

pub(crate) mod chrome;
pub(crate) mod modal_layer;
pub(crate) mod region;
pub(crate) mod status_bar;
mod top_bar;

use gpui::{
    AnyElement, AnyView, AppContext as _, Context, Entity, IntoElement, StyleRefinement, Styled,
    Window, px,
};

use crate::app::Workspace;
pub(crate) use region::{
    FolderView, MobileLibrary, Palette, PhoneDock, PhoneTopBar, Sidebar, StatusBar, TopBar,
    TouchSidebar,
};

/// The region views of a window, made when first drawn.
#[derive(Default)]
pub(crate) struct Views {
    pub(crate) sidebar: Option<Entity<Sidebar>>,
    pub(crate) top_bar: Option<Entity<TopBar>>,
    pub(crate) status_bar: Option<Entity<StatusBar>>,
    pub(crate) palette: Option<Entity<Palette>>,
    pub(crate) folder: Option<Entity<FolderView>>,
    pub(crate) touch_sidebar: Option<Entity<TouchSidebar>>,
    pub(crate) mobile_library: Option<Entity<MobileLibrary>>,
    pub(crate) phone_dock: Option<Entity<PhoneDock>>,
    pub(crate) phone_top_bar: Option<Entity<PhoneTopBar>>,
}

impl Workspace {
    /// The library sidebar as a cached view, `width` wide.
    pub(crate) fn cached_sidebar(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .sidebar
            .get_or_insert_with(|| cx.new(|cx| Sidebar::new(&ws, sidebar_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().w(px(width)).h_full().flex_none())
            .into_any_element()
    }

    /// The touch-density sidebar (Expanded layout) as a cached view: its rows were built and measured on every
    /// draw, 0.4 ms of a Graph pan step.
    pub(crate) fn cached_touch_sidebar(
        &mut self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .touch_sidebar
            .get_or_insert_with(|| cx.new(|cx| TouchSidebar::new(&ws, touch_sidebar_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().w(px(width)).h_full().flex_none())
            .into_any_element()
    }

    /// The desktop top bar as a cached view.
    pub(crate) fn cached_top_bar(
        &mut self,
        layout: crate::delu_mobile::Layout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .top_bar
            .get_or_insert_with(|| cx.new(|cx| TopBar::new(&ws, top_bar::build, cx)))
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w_full()
                    .h(px(top_bar::height(layout)))
                    .flex_none(),
            )
            .into_any_element()
    }

    /// A folder's page as a cached view filling its slot.
    pub(crate) fn cached_folder(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .folder
            .get_or_insert_with(|| cx.new(|cx| FolderView::new(&ws, folder_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().size_full())
            .into_any_element()
    }

    /// The phone's home screen (its library) as a cached view filling its slot.
    pub(crate) fn cached_mobile_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .mobile_library
            .get_or_insert_with(|| {
                cx.new(|cx| MobileLibrary::new(&ws, Workspace::mobile_library, cx))
            })
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().size_full())
            .into_any_element()
    }

    /// The phone's top bar as a cached view.
    pub(crate) fn cached_phone_top_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .phone_top_bar
            .get_or_insert_with(|| {
                cx.new(|cx| PhoneTopBar::new(&ws, Workspace::phone_top_bar_view, cx))
            })
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().w_full().flex_none())
            .into_any_element()
    }

    /// The phone's dock as a cached view.
    pub(crate) fn cached_phone_dock(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .phone_dock
            .get_or_insert_with(|| cx.new(|cx| PhoneDock::new(&ws, Workspace::phone_dock, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().w_full().flex_none())
            .into_any_element()
    }

    /// The palette as a cached view over the whole window (empty while closed).
    pub(crate) fn cached_palette(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .palette
            .get_or_insert_with(|| cx.new(|cx| Palette::new(&ws, palette_build, cx)))
            .clone();
        AnyView::from(v)
            .cached(StyleRefinement::default().absolute().size_full())
            .into_any_element()
    }

    /// Renders the palette alone: its query, selection or hover changed, nothing else did.
    pub(crate) fn notify_palette(&self, cx: &mut Context<Self>) {
        match &self.shell_views.palette {
            Some(p) => p.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    /// The status bar as a cached view; `safe_bottom` is the home-indicator inset on touch layouts.
    pub(crate) fn cached_status_bar(
        &mut self,
        safe_bottom: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ws = cx.entity();
        let v = self
            .shell_views
            .status_bar
            .get_or_insert_with(|| cx.new(|cx| StatusBar::new(&ws, status_bar::build, cx)))
            .clone();
        AnyView::from(v)
            .cached(
                StyleRefinement::default()
                    .w_full()
                    .h(px(status_bar::height(safe_bottom)))
                    .flex_none(),
            )
            .into_any_element()
    }
}

fn touch_sidebar_build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    w.render_touch_sidebar(crate::delu_mobile::TOUCH_SIDEBAR_W, window, cx)
}

fn folder_build(w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    crate::hot::call(|| w.render_folder(window, cx))
}

fn palette_build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    w.render_palette(window, cx)
        .unwrap_or_else(|| gpui::div().into_any_element())
}

fn sidebar_build(
    w: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let width = w.sidebar_w(window);
    crate::hot::call(|| w.render_delu_sidebar(width, window, cx))
}
