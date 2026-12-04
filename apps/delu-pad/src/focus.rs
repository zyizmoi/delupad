//! 专注模式: the open document alone in its window. The sidebar folds away and the header's
//! crumbs and buttons go; on macOS the traffic lights go too (Windows: the caption buttons).
//! A strip along the window's top brings them back while the pointer is on it, with 退出 where
//! the header's buttons were. That button, ⌘. (Ctrl+Shift+Enter on Windows) or Esc leave it, and the
//! sidebar comes back as it was. Page width, size and 阅读模式 are the document's, untouched.
//! Not remembered, like 窗口保持在最前 and iA Writer's or Typora's own: a reopened window shows
//! everything. See the retired design notes.
#![allow(
    unsafe_code,
    reason = "AppKit window focus through Objective-C messages"
)]

use crate::app::{HEADER_H, Workspace};
use crate::ui::TitleBarExt;
use gpui::*;
use std::time::Duration;
use web_time::Instant;

actions!(workspace, [ToggleFocus]);

/// ⌘. on macOS, Ulysses' 隐藏界面 and Craft's Focus Mode. Windows takes Ctrl+Shift+Enter:
/// Ctrl+. is Microsoft Pinyin's 中英文标点 switch, and F11 is already full screen there.
pub const KEY: &str = if cfg!(target_os = "macos") {
    "cmd-."
} else {
    "ctrl-shift-enter"
};
/// The key as the UI writes it.
pub fn hint() -> &'static str {
    crate::shortcuts::hint(
        "workspace::ToggleFocus",
        if cfg!(target_os = "macos") {
            "⌘ + ."
        } else {
            "Ctrl + Shift + Enter"
        },
    )
}

pub fn bind_keys(cx: &mut App) {
    // Bound as written on each platform (`pc_binding` would read ctrl-shift-enter as Cocoa's).
    cx.bind_keys([KeyBinding::new(KEY, ToggleFocus, None)]);
}

/// The menu row's glyph: the four corners of a page filling its frame (Nucleo expand).
pub const ICON: &str = "expand";
/// How long the pointer may be off the strip before its controls fade: crossing it on the
/// way to the menu bar, or overshooting the button, leaves them.
const LINGER: Duration = Duration::from_millis(400);
const FADE_IN: f32 = 0.15;
const FADE_OUT: f32 = 0.15;
/// The 「…」 menu's switch slides on (`design::Switch`, 150ms) before the window empties.
const SLIDE: Duration = crate::design::motion::SHORT;

/// What the window showed before, to put back on leaving.
struct Saved {
    sidebar_open: bool,
    sidebar_auto_hidden: bool,
}

/// A window's 专注模式 and its top strip's fade.
pub struct Focus {
    saved: Option<Saved>,
    /// The menu's switch was clicked and is sliding on; 专注模式 starts when it is there.
    pending: bool,
    reveal: bool,
    /// The strip's opacity when `reveal` last changed, and when its fade starts.
    from: f32,
    since: Instant,
    /// The traffic lights' alpha last given to AppKit.
    lights: std::cell::Cell<f32>,
}
impl Default for Focus {
    fn default() -> Self {
        Focus {
            saved: None,
            pending: false,
            reveal: false,
            from: 0.,
            since: Instant::now(),
            lights: std::cell::Cell::new(1.),
        }
    }
}
impl Focus {
    pub fn on(&self) -> bool {
        self.saved.is_some()
    }
    /// In 专注模式: whether the sidebar was there before (or only away while the window was narrow).
    pub fn sidebar_before(&self) -> Option<bool> {
        self.saved
            .as_ref()
            .map(|s| s.sidebar_open || s.sidebar_auto_hidden)
    }
    /// What the 「…」 menu's switch shows: on, or sliding there.
    pub fn switch(&self) -> bool {
        self.on() || self.pending
    }
    /// The strip's controls, 0 (gone) to 1. 动画 › 丰富 fades them; 克制 shows and hides at once.
    pub fn opacity(&self) -> f32 {
        let target = if self.reveal { 1. } else { 0. };
        let now = Instant::now();
        if now < self.since {
            return self.from;
        }
        if !crate::settings::motion_high() {
            return target;
        }
        let t = ((now - self.since).as_secs_f32() / if self.reveal { FADE_IN } else { FADE_OUT })
            .min(1.);
        let e = 1. - (1. - t) * (1. - t);
        self.from + (target - self.from) * e
    }
    fn moving(&self) -> bool {
        let fade = if crate::settings::motion_high() {
            if self.reveal { FADE_IN } else { FADE_OUT }
        } else {
            0.
        };
        Instant::now() < self.since + Duration::from_secs_f32(fade)
    }
    pub fn set_reveal(&mut self, on: bool) {
        if on == self.reveal {
            return;
        }
        self.from = self.opacity();
        self.reveal = on;
        self.since = if on {
            Instant::now()
        } else {
            Instant::now() + LINGER
        };
    }
}

/// The standard window buttons' diameter (AppKit's regular size), and the gap between two.
const LIGHT_D: f32 = 14.;
const LIGHT_GAP: f32 = 6.;
/// How far in the first light sits.
const LIGHTS_X: f32 = 20.;

/// Where the traffic lights sit: the middle of the header row (`HEADER_H`, the title-bar row of
/// design/mockup.html's `.sb-top`, 44pt, which the web build's dots share), 20pt in. AppKit lays
/// the lights out in a bar of height `light + 2 * y`, so this `y` centres them in that row.
pub fn lights_at() -> Point<Pixels> {
    point(px(LIGHTS_X), px((HEADER_H - LIGHT_D) / 2.))
}

/// Give the traffic lights `alpha` (macOS; elsewhere the app draws its own controls). At 0
/// they are hidden as well, so an unseen 关闭 takes no click. Showing or hiding them has AppKit
/// lay out its title bar again, at its own height: they are put back on the header's middle.
fn lights(window: &Window, alpha: f32) {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::runtime::{NO, Object, YES};
        use objc::{msg_send, sel, sel_impl};
        let handle = crate::printing::parent_of(window);
        if handle == 0 {
            return;
        }
        let win: *mut Object = msg_send![handle as *mut Object, window];
        if win.is_null() {
            return;
        }
        // NSWindowCloseButton, NSWindowMiniaturizeButton, NSWindowZoomButton
        for kind in 0..3usize {
            let b: *mut Object = msg_send![win, standardWindowButton: kind];
            if b.is_null() {
                continue;
            }
            let _: () = msg_send![b, setHidden: if alpha <= 0. { YES } else { NO }];
            let _: () = msg_send![b, setAlphaValue: alpha as f64];
        }
        window.set_traffic_light_position(lights_at());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, alpha);
}

/// ✕ 退出: the button the strip shows at the right, on the header row's line (a ghost, as the
/// header's buttons).
#[cfg(not(target_family = "wasm"))] // only the native gallery shows it
pub fn exit_button(id: impl Into<ElementId>) -> crate::design::Button {
    crate::design::Button::ghost(id)
        .sized(crate::design::ButtonSize::Sm)
        .optical()
        .icon("x")
        .label(crate::settings::text("退出"))
}

impl Workspace {
    /// Whether 专注模式 can start here: a document's own page (not a 数据库 or 画板 file).
    pub fn can_focus(&self, cx: &App) -> bool {
        self.view == crate::app::View::Doc
            && self.current.is_some()
            && self.editor.as_ref().is_none_or(|e| {
                let e = e.read(cx);
                !e.table_file && !e.board_file
            })
    }

    pub fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode.on() {
            self.leave_focus(window, cx)
        } else {
            self.enter_focus(cx)
        }
    }

    /// The 「…」 menu's switch: on, it slides over in the open menu, then the menu closes with
    /// the rest of the window. There is no menu to turn it off from; leaving is the strip's 退出,
    /// the shortcut or Esc, and the switch reads off again next time.
    pub fn focus_switch(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode.switch() {
            return;
        }
        self.focus_mode.pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLIDE).await;
            let _ = this.update(cx, |w, cx| {
                w.focus_mode.pending = false;
                w.enter_focus(cx);
            });
        })
        .detach();
    }

    /// The bars that change with 专注模式 fade in when it starts or ends (design/motion.md, "Focus mode").
    /// Not at the first frame, and not at the Reduced level beyond a short fade.
    pub(crate) fn chrome_fade(&self, id: &'static str, el: AnyElement) -> AnyElement {
        let a = crate::design::motion::arrive((id, self.chrome_epoch), el);
        if self.chrome_epoch == 0 {
            a.over(Duration::ZERO).into_any_element()
        } else {
            a.over(crate::design::motion::SHORT).into_any_element()
        }
    }

    pub fn enter_focus(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode.on() || !self.can_focus(cx) {
            return;
        }
        self.chrome_epoch = self.chrome_epoch.wrapping_add(1).max(1);
        self.sidebar_user = true;
        self.doc_menu = false;
        self.doc_sub = None;
        self.focus_mode.saved = Some(Saved {
            sidebar_open: self.sidebar_open,
            sidebar_auto_hidden: self.sidebar_auto_hidden,
        });
        self.focus_mode.reveal = false;
        self.focus_mode.from = 0.;
        self.sidebar_open = false;
        self.sidebar_auto_hidden = false;
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.focus_mode = true;
                cx.notify();
            });
        }
        self.reader_set_calm(true, cx);
        cx.notify();
    }

    pub fn leave_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.focus_mode.saved.take() else {
            return;
        };
        self.chrome_epoch = self.chrome_epoch.wrapping_add(1).max(1);
        self.sidebar_user = true;
        if saved.sidebar_open && !self.sidebar_open {
            self.sidebar_epoch = self.sidebar_epoch.wrapping_add(1);
        }
        self.sidebar_open = saved.sidebar_open;
        self.sidebar_auto_hidden = saved.sidebar_auto_hidden;
        self.focus_mode.reveal = false;
        self.focus_mode.lights.set(1.);
        lights(window, 1.);
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.focus_mode = false;
                cx.notify();
            });
        }
        self.reader_set_calm(false, cx);
        cx.notify();
    }

    /// Each frame: leave when the page is no longer a document's, and keep the traffic lights
    /// with the strip. In full screen the system has the title bar, and they are left alone.
    pub(crate) fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_mode.on() {
            return;
        }
        if !self.can_focus(cx) {
            return self.leave_focus(window, cx);
        }
        if let Some(ed) = &self.editor
            && !ed.read(cx).focus_mode
        {
            ed.update(cx, |e, cx| {
                e.focus_mode = true;
                cx.notify();
            });
        }
        let alpha = if window.is_fullscreen() {
            1.
        } else {
            self.focus_mode.opacity()
        };
        if (alpha - self.focus_mode.lights.get()).abs() > 0.004 {
            self.focus_mode.lights.set(alpha);
            lights(window, alpha);
        }
        if self.focus_mode.moving() {
            window.request_animation_frame();
        }
    }

    /// The header in 专注模式: an empty strip that drags the window like a title bar and, while
    /// the pointer is on it, shows 退出 where the header's buttons end, as far from the edge.
    pub(crate) fn focus_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::delu_mobile::{self, Layout};
        use crate::delu_theme::{Token, color};
        let env = delu_mobile::env(cx);
        if env.layout != Layout::Wide {
            // touch layouts (design/mockup-mobile.html `.fbar`): a pill that leaves focus, with the
            // pinned note's glyph beside it on tablets
            let phone = env.layout == Layout::Compact;
            return div()
                .id("focus-bar")
                .flex_none()
                .child(
                    div()
                        .h(px(48.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(10.))
                        .pr(px(if phone { 7. } else { 10. }))
                        .pl(px(16.))
                        .children(if phone {
                            None
                        } else {
                            self.reader_focus_status()
                        })
                        .child(
                            div()
                                .id("focus-exit")
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(36.))
                                .pl(px(12.))
                                .pr(px(if phone { 6. } else { 12. }))
                                .rounded_full()
                                .border_1()
                                .border_color(color(Token::Rule2))
                                .cursor_pointer()
                                .font_family(crate::theme::UI_FONT)
                                .text_size(px(if phone { 14. } else { 13.5 }))
                                .font_weight(gpui::FontWeight(600.))
                                .text_color(color(Token::Ink2))
                                .on_click(cx.listener(|w, _, window, cx| w.leave_focus(window, cx)))
                                .child("Focus")
                                .child(if phone || !env.input.shortcut_hints() {
                                    crate::design::icon("x", 16., color(Token::Ink2))
                                        .into_any_element()
                                } else {
                                    crate::design::Kbd::new(if cfg!(target_os = "macos") {
                                        "\u{2318}."
                                    } else {
                                        "\u{2303}\u{21e7}\u{21b5}"
                                    })
                                    .into_any_element()
                                }),
                        ),
                )
                .into_any_element();
        }
        div()
            .id("focus-bar")
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .pr(px(crate::ui::header_right_inset()))
            .title_bar()
            .on_hover(cx.listener(|w, on: &bool, _, cx| {
                w.focus_mode.set_reveal(*on);
                cx.notify();
            }))
            .gap(px(16.))
            .children(self.reader_focus_status())
            .child(
                div()
                    .id("focus-exit")
                    .no_drag()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .font_family(crate::theme::UI_FONT)
                    .text_size(px(12.5))
                    .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                    .on_click(cx.listener(|w, _, window, cx| w.leave_focus(window, cx)))
                    .child("Focus")
                    .child(crate::design::Kbd::new(if cfg!(target_os = "macos") {
                        "\u{2318}."
                    } else {
                        "\u{2303}\u{21e7}\u{21b5}"
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{HEADER_H, LIGHT_D, LIGHT_GAP, lights_at};

    // `use gpui::*` in the parent would make a bare `#[test]` ambiguous with gpui's; this module avoids the glob.
    #[test]
    fn lights_sit_on_the_title_bar_row() {
        let at = lights_at();
        assert!((f32::from(at.y) * 2. + LIGHT_D - HEADER_H).abs() < f32::EPSILON);
        assert!(
            crate::theme::TRAFFIC_LIGHTS_W >= f32::from(at.x) + 3. * LIGHT_D + 2. * LIGHT_GAP + 8.
        );
    }
}
