//! Set up with Cloudflare is on desktop only: the web build has no sync, and a phone joins.

use gpui::*;

use super::sheet::{SheetContent, WayOut};
use crate::app::Workspace;

pub(super) fn offered() -> bool {
    false
}

impl Workspace {
    pub(super) fn dsync_cf_open(&mut self, _: &mut Context<Self>) {}

    pub(super) fn dsync_cf_update_open(&mut self, _: &mut Context<Self>) {}

    pub(super) fn dsync_cf_reset_open(&mut self, _: &mut Context<Self>) {}

    pub(crate) fn dsync_cf_remove_open(&mut self, _: &mut Context<Self>) {}

    pub(super) fn dsync_cf_check_version(&mut self, _: &mut Context<Self>) {}

    pub(super) fn dsync_cf_way_out(&self, _: &App) -> Option<WayOut> {
        None
    }

    pub(super) fn dsync_cf_sheet(&self, _: &mut Context<Self>) -> Option<SheetContent> {
        None
    }
}
