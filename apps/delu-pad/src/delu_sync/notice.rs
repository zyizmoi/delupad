//! The sign, outside Settings, that Delu Sync waits for the person: words in the
//! status bar, and the banner strip over a phone's note and library. It reads the
//! same saved stop as the Settings rows ([`DeluStop`]), and pressing it opens
//! the row that says why.

use std::path::Path;
use std::time::Duration;

use gpui::*;

use super::dsync::{DeluFailure, DeluStop};
use super::prefs;
use crate::app::{View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::ui::TipExt as _;

/// The words of the sign, the same for every reason.
pub(crate) const NOT_SYNCING: &str = "Not syncing";

/// The phone's strip does not come or go within this long of a keystroke.
const TYPING_PAUSE_MS: u64 = 1_500;

/// A server out of reach needs the person after this long with nothing synced.
const SILENT_SECS: u64 = 7 * 24 * 60 * 60;

/// Whether the phone's strip is up. It pushes the text, so it changes only when
/// a note is opened, the app comes back, or typing pauses.
#[derive(Debug, Default)]
pub(crate) struct StripLatch {
    shown: bool,
    note: Option<String>,
    typed_ms: Option<u64>,
    /// A wake-up is on its way, to ask again once typing has paused.
    armed: bool,
}

impl StripLatch {
    /// The person typed in the note.
    pub(crate) fn typed(&mut self, now_ms: u64) {
        self.typed_ms = Some(now_ms);
    }

    /// The window came back to the front.
    pub(crate) fn returned(&mut self) {
        self.typed_ms = None;
    }

    /// Moves toward `want` for the screen showing `note` (`None`: the library).
    /// Returns how long to wait before asking again, when typing holds it.
    fn settle(&mut self, want: bool, note: Option<&str>, now_ms: u64) -> Option<u64> {
        let opened = self.note.as_deref() != note;
        if opened {
            self.note = note.map(str::to_owned);
        }
        if want == self.shown {
            return None;
        }
        let wait = self
            .typed_ms
            .map(|at| TYPING_PAUSE_MS.saturating_sub(now_ms.saturating_sub(at)))
            .filter(|left| *left > 0 && !opened);
        if wait.is_none() {
            self.shown = want;
        }
        wait
    }
}

/// The banner strip above a note (DESIGN.md §7, Banners): one line at the top
/// of the page, on `--paper-2` over a hairline.
pub(crate) fn banner_strip(phone: bool) -> Div {
    div()
        .flex_none()
        .h(px(if phone { 56. } else { 36. }))
        .px(px(if phone { 14. } else { 20. }))
        .flex()
        .items_center()
        .gap(px(10.))
        .bg(delu::color(Token::Paper2))
        .border_b_1()
        .border_color(delu::color(Token::Rule))
        .font_family(crate::theme::ui_family())
        .text_size(px(if phone { 13.5 } else { 12.5 }))
        .line_height(px(17.5))
        .text_color(delu::color(Token::Ink2))
}

/// The strip's one button, `height` px tall.
pub(crate) fn banner_button(id: &'static str, label: &'static str, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .flex_none()
        .h(px(height))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(delu::color(Token::Rule2))
        .bg(delu::color(Token::Raised))
        .text_size(px(12.))
        .font_weight(FontWeight(650.))
        .text_color(delu::color(Token::Ink))
        .cursor_pointer()
        .child(label)
}

impl Workspace {
    /// Why this library's Delu Sync waits for the person, if it does.
    pub(crate) fn dsync_stop(&self) -> Option<DeluFailure> {
        if super::gate::dsync_off() {
            return None;
        }
        let stop = prefs::delu_stop()?;
        let root = self.sync_library_root()?;
        (Path::new(&stop.root) == root).then_some(stop.why)
    }

    /// What the sign outside Settings shows: the stop, unless the person has
    /// paused Delu Sync here themselves.
    pub(crate) fn dsync_needs_you(&self) -> Option<DeluFailure> {
        let why = self.dsync_stop()?;
        (!prefs::get().delu_paused).then_some(why)
    }

    /// Records or clears the stop: the one place a round writes it. A round
    /// that ends after the person turned Delu Sync off says nothing.
    pub(crate) fn dsync_set_stop(&mut self, why: Option<DeluFailure>, cx: &mut Context<Self>) {
        let p = prefs::get();
        if !p.delu_enabled {
            return;
        }
        let stop = why.map(|why| DeluStop {
            why,
            root: p.delu_root.clone(),
        });
        if p.delu_stop != stop {
            let _ = prefs::update(|p| p.delu_stop = stop);
            // Every window's sign reads it.
            cx.refresh_windows();
        }
    }

    /// Whether the saved stop is a server that went back in time.
    pub(crate) fn dsync_went_back(&self) -> bool {
        matches!(prefs::delu_stop(), Some(s) if s.why == DeluFailure::ServerWentBack)
    }

    /// Records the stop after a round that got through: only what still holds
    /// a change back (`waiting`) stays.
    pub(crate) fn dsync_after_round(
        &mut self,
        unknown_version: bool,
        waiting: Option<DeluFailure>,
        cx: &mut Context<Self>,
    ) {
        let stop = match waiting {
            _ if unknown_version => Some(DeluFailure::UpdateNeeded),
            Some(why) if why.needs_you() => Some(why),
            // A passing refusal says nothing about a full server. A spent day does: nothing
            // gets through until midnight, and a server still full says so again then.
            Some(why)
                if why != DeluFailure::DailyLimit
                    && matches!(prefs::delu_stop(), Some(s) if s.why == DeluFailure::ServerFull) =>
            {
                return;
            }
            Some(DeluFailure::Unreachable) if self.dsync_long_silent() => {
                Some(DeluFailure::Unreachable)
            }
            _ => None,
        };
        self.dsync_set_stop(stop, cx);
    }

    /// Records the stop after a round that failed. What passes by itself
    /// leaves an earlier stop standing.
    pub(crate) fn dsync_after_failed_round(&mut self, why: &DeluFailure, cx: &mut Context<Self>) {
        let silent = *why == DeluFailure::Unreachable
            && prefs::delu_stop().is_none()
            && self.dsync_long_silent();
        if why.needs_you() || silent {
            self.dsync_set_stop(Some(why.clone()), cx);
        } else if *why == DeluFailure::DailyLimit
            && matches!(prefs::delu_stop(), Some(s) if s.why == DeluFailure::ServerFull)
        {
            // The day's limit is what stops sync now.
            self.dsync_set_stop(None, cx);
        }
    }

    /// Whether a server out of reach has become the person's to look at:
    /// nothing has synced for seven days and a note here changed since.
    pub(crate) fn dsync_long_silent(&self) -> bool {
        let p = prefs::get();
        let last = p.delu_last_sync_secs;
        if last == 0 || crate::clock::unix_ms() / 1000 < last + SILENT_SECS {
            return false;
        }
        let root = Path::new(&p.delu_root);
        self.entries
            .iter()
            .any(|e| e.meta.modified > last && self.store.top_path(&e.top).as_deref() == Some(root))
    }

    /// The status bar's words, pressable.
    pub(crate) fn dsync_status_sign(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let why = self.dsync_needs_you()?;
        let reason = super::not_syncing::said(
            &why,
            &self.sync.native.delu_returned,
            Self::dsync_until_quit(cx),
        );
        let ink = delu::color(Token::Ink);
        let sign = div()
            .id("sync-sign")
            .debug_selector(|| "sync-sign".into())
            .role(Role::Button)
            .aria_label(format!("{NOT_SYNCING}. {reason}"))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(4.))
            .rounded(px(4.))
            .text_color(ink)
            .cursor_pointer()
            .hover(|d| d.bg(delu::color(Token::Paper3)))
            .child(crate::ui::icon("triangle-alert", 12., ink))
            .child(NOT_SYNCING)
            .tip_above(&reason, None)
            .on_click(cx.listener(|w, _, _, cx| w.dsync_show_why(cx)));
        Some(crate::design::focus::focusable(sign, 4.).into_any_element())
    }

    /// The strip over a phone's note or library, settled for this frame.
    pub(crate) fn dsync_strip(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if crate::delu_mobile::metrics::current() != crate::delu_mobile::Layout::Compact
            || self.focus_mode.on()
        {
            return None;
        }
        let want = self.dsync_needs_you().is_some();
        let note = match self.view {
            View::Doc => self.current.as_deref(),
            _ => None,
        };
        let latch = &mut self.sync.native.delu_strip;
        if let Some(wait) = latch.settle(want, note, crate::clock::unix_ms())
            && !latch.armed
        {
            latch.armed = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                let _ = this.update(cx, |w, cx| {
                    w.sync.native.delu_strip.armed = false;
                    cx.notify();
                });
            })
            .detach();
        }
        self.dsync_strip_as_settled(cx)
    }

    /// The strip as the last frame left it, for a picture of that screen.
    pub(crate) fn dsync_strip_as_settled(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dsync_strip_up() {
            return None;
        }
        let why = banner_button("sync-strip-why", "See why", 44.)
            .on_click(cx.listener(|w, _, _, cx| w.dsync_show_why(cx)));
        Some(
            banner_strip(true)
                .id("sync-strip")
                .debug_selector(|| "sync-strip".into())
                .child(crate::ui::icon(
                    "triangle-alert",
                    16.,
                    delu::color(Token::Ink2),
                ))
                .child(div().flex_1().min_w_0().child(NOT_SYNCING))
                .child(crate::design::focus::focusable(why, 6.))
                .into_any_element(),
        )
    }

    /// Whether the phone's strip holds the top of the page, so the banners below
    /// it in order wait.
    pub(crate) fn dsync_strip_up(&self) -> bool {
        self.sync.native.delu_strip.shown
            && !self.focus_mode.on()
            && crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact
    }

    /// Opens Settings at the row that says why syncing stopped.
    pub(crate) fn dsync_show_why(&mut self, cx: &mut Context<Self>) {
        super::ui::ensure_ui(cx);
        cx.global::<super::ui::SyncUi>().seek_stop.set(true);
        self.open_settings(crate::settings::Page::Sync, cx);
    }

    /// `row`, which the sign's press brings to the top of the settings page.
    pub(crate) fn dsync_stop_anchor(&self, row: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let seek = cx.global::<super::ui::SyncUi>().seek_stop.clone();
        let workspace = cx.weak_entity();
        div()
            .relative()
            .w_full()
            .debug_selector(|| "sync-stop-row".into())
            .child(row)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        if seek.replace(false) {
                            window.defer(cx, move |_, cx| {
                                let _ = workspace.update(cx, |w, cx| {
                                    w.scroll_settings_to(bounds.top(), cx);
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// Scrolls the settings page so that `top`, as last painted, is at its top.
    pub(crate) fn scroll_settings_to(&mut self, top: Pixels, cx: &mut Context<Self>) {
        let scroll = &self.settings_scroll;
        let mut offset = scroll.offset();
        let max = scroll.max_offset().y.max(px(0.));
        offset.y = (offset.y + scroll.bounds().top() - top).clamp(-max, px(0.));
        scroll.set_offset(offset);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring `gpui::test` in over the built-in `#[test]`.
    use super::StripLatch;

    #[test]
    fn the_strip_waits_for_typing_to_pause() {
        let mut latch = StripLatch::default();
        latch.settle(false, Some("a"), 0);
        latch.typed(10_000);
        assert_eq!(latch.settle(true, Some("a"), 10_500), Some(1_000));
        assert!(!latch.shown, "it does not push the text mid-word");
        assert_eq!(latch.settle(true, Some("a"), 11_500), None);
        assert!(latch.shown);
        // Going is a jump too.
        latch.typed(20_000);
        assert_eq!(latch.settle(false, Some("a"), 20_100), Some(1_400));
        assert!(latch.shown);
        assert_eq!(latch.settle(false, Some("a"), 21_500), None);
        assert!(!latch.shown);
    }

    #[test]
    fn opening_a_note_or_coming_back_does_not_wait() {
        let mut latch = StripLatch::default();
        latch.settle(false, Some("a"), 0);
        latch.typed(10_000);
        assert_eq!(latch.settle(true, Some("b"), 10_001), None);
        assert!(latch.shown, "another note was opened");
        latch.typed(20_000);
        latch.returned();
        assert_eq!(latch.settle(false, Some("b"), 20_001), None);
        assert!(!latch.shown, "the app came back");
    }
}
