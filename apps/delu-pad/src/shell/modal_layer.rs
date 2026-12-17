//! One entity that owns the open modal, its focus and its dismissal (Zed's `ModalLayer`,
//! `zed:crates/workspace/src/modal_layer.rs:95-143`, `:224`). Nothing in the app shows its
//! dialogs through it yet: the palette moves in with batch 5 of perf-shell-plan.md.
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "first user is the palette, batch 5 of perf-shell-plan.md"
    )
)]

use crate::design::focus::HoldsFocus as _;
use gpui::{
    AnyView, AppContext as _, Context, DismissEvent, EventEmitter, FocusHandle, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, div,
};

/// A view that can be shown in the layer; it emits `DismissEvent` to close itself.
pub(crate) trait ModalView: gpui::Focusable + EventEmitter<DismissEvent> + Render {}
impl<T: gpui::Focusable + EventEmitter<DismissEvent> + Render> ModalView for T {}

struct Active {
    modal: AnyView,
    _dismiss: Subscription,
    /// What had focus before the modal opened, given back when it closes.
    previous: Option<FocusHandle>,
}

/// Holds at most one modal.
#[derive(Default)]
pub(crate) struct ModalLayer {
    active: Option<Active>,
}

impl ModalLayer {
    /// Shows the modal `build` makes, or hides the open one when there is one (a second press of
    /// the same shortcut). Focus moves to the modal and returns on close.
    pub(crate) fn toggle<V: ModalView + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) {
        if self.active.is_some() {
            self.hide(window, cx);
            return;
        }
        let modal = cx.new(|cx| build(window, cx));
        let previous = crate::design::focus::holder(window, cx);
        let dismiss = cx.subscribe_in(&modal, window, |this, _, _: &DismissEvent, window, cx| {
            this.hide(window, cx);
        });
        let focus = gpui::Focusable::focus_handle(modal.read(cx), cx);
        window.focus(&focus, cx);
        self.active = Some(Active {
            modal: modal.into(),
            _dismiss: dismiss,
            previous,
        });
        cx.notify();
    }

    /// Closes the open modal; false when there was none.
    pub(crate) fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        if let Some(prev) = active.previous {
            window.focus(&prev, cx);
        }
        cx.notify();
        true
    }

    /// Whether a modal is open.
    pub(crate) fn is_open(&self) -> bool {
        self.active.is_some()
    }
}

impl Render for ModalLayer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let d = div().absolute().inset_0();
        match &self.active {
            Some(a) => d.child(a.modal.clone()),
            None => d,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    struct Dialog(FocusHandle);
    impl EventEmitter<DismissEvent> for Dialog {}
    impl gpui::Focusable for Dialog {
        fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
            self.0.clone()
        }
    }
    impl Render for Dialog {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().holds(&self.0)
        }
    }

    #[gpui::test]
    fn a_modal_toggles_and_dismisses_itself(cx: &mut TestAppContext) {
        let (layer, cx): (_, &mut VisualTestContext) =
            cx.add_window_view(|_, _| ModalLayer::default());
        layer.update_in(cx, |l, window, cx| {
            l.toggle(window, cx, |_, cx| Dialog(cx.focus_handle()));
            assert!(l.is_open());
            l.toggle(window, cx, |_, cx| Dialog(cx.focus_handle()));
            assert!(!l.is_open(), "the second toggle hides it");
            assert!(!l.hide(window, cx));
            l.toggle(window, cx, |_, cx| Dialog(cx.focus_handle()));
        });
        // the modal's own dismiss closes the layer
        layer.update_in(cx, |l, _, cx| {
            let m = l
                .active
                .as_ref()
                .unwrap()
                .modal
                .clone()
                .downcast::<Dialog>()
                .unwrap();
            m.update(cx, |_, cx| cx.emit(DismissEvent));
        });
        cx.run_until_parked();
        layer.read_with(cx, |l, _| assert!(!l.is_open()));
    }
}
