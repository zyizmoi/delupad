//! The web build makes no share links: a page cannot reach a server its build did not name, and
//! has nowhere to keep the sharing key. These are the calls the shared code makes, doing nothing.

use gpui::{AnyElement, Context, Window};

use crate::app::Workspace;

/// There is no panel on the web.
#[derive(Debug, Clone)]
pub(crate) enum SharePanel {}

#[allow(
    clippy::unused_self,
    clippy::needless_pass_by_ref_mut,
    reason = "the desktop's signatures"
)]
impl Workspace {
    pub(crate) fn share_saved(&mut self, _: &str, _: &mut Context<Self>) {}

    pub(crate) fn share_left(&mut self, _: &str, _: &mut Context<Self>) {}

    pub(crate) fn share_flush(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn share_commented(&mut self, _: &str, _: &mut Context<Self>) {}

    pub(crate) fn share_skipped_changed(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn share_retry(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn share_listed(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn share_in(
        &self,
        _: &[delu_doc::store::EntryKey],
        _: &mut Context<Self>,
    ) -> Vec<(delu_doc::store::EntryKey, String)> {
        Vec::new()
    }

    pub(crate) fn share_deleted(
        &mut self,
        _: &[(delu_doc::store::EntryKey, String)],
        _: &[delu_doc::store::EntryKey],
        _: &mut Context<Self>,
    ) {
    }

    pub(crate) fn share_marked(&self, _: &str, _: &mut Context<Self>) -> bool {
        false
    }

    pub(crate) fn close_share_panel(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn open_share_panel(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    pub(crate) fn render_share_panel(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }
}
