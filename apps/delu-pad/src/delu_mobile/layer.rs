//! The touch layer: everything phase one draws over the editor by itself. The selection bar and
//! its two handles, the long press and handle drags that feed them, the note being written, and
//! the keyboard toolbar. One view per editor, created by [`Workspace::mobile_layer`], so the
//! shell only has to place it (a single hook in the root render).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, EntityId, Focusable, InteractiveElement,
    IntoElement, LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, Subscription,
    TouchDragEvent, TouchPhase, WeakEntity, Window, canvas, deferred, div, point, px,
};

use super::selection::{self, BarItem, BarSlot, BarTight};
use super::toolbar::{self, ToolKey, ToolbarMode};
use super::{Env, InputMode};
use crate::app::Workspace;
use crate::delu_reader::Writing;
use crate::delu_theme::{self as delu, Token};
use crate::editor::keymap as k;
use crate::editor::touch::TouchGeometry;
use crate::editor::view::Editor;
use crate::input::TextField;

/// Which selection handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

/// The layer's state.
pub(crate) struct TouchLayer {
    ws: WeakEntity<Workspace>,
    ed: Entity<Editor>,
    /// The phone bar's Aa format group is open.
    format_open: bool,
    /// The format group's link step (Link to a note / Link to a website).
    link_open: bool,
    drag: Option<Edge>,
    /// A long press lifted a selection; the finger moves the run.
    lifting: bool,
    /// A press claimed a handle's square while it was on the selected text: a finger that stays
    /// still lifts the text when the long press would have fired, and one that moves first
    /// drags the handle. `lift_token` retires the timer when it does.
    lift_at: Option<Point<Pixels>>,
    lift_token: u64,
    /// "Hide keyboard" was pressed: the toolbar stays away until the next tap in the text.
    dismissed: bool,
    /// The on-screen keyboard was up at the last frame. It coming back is the "next tap in the
    /// text" that clears `dismissed` (the tap that shows the IME again).
    kbd: bool,
    /// The keyboard toolbar's scrolling part, tracked so its edges can fade where keys
    /// remain beyond them (design-notes 11.8).
    kb_toolbar_scroll: gpui::ScrollHandle,
    /// The selection's ends as of the last paint: the editor's layout exists only after it paints.
    geo: Rc<Cell<Option<TouchGeometry>>>,
    /// The clipboard holds something to paste, asked (never read) when a bar comes up: Android
    /// shows a notice whenever an app reads the clipboard, so Paste is offered on this answer and
    /// the clipboard is read on the tap.
    clip: bool,
    /// A bar was up at the last frame: the next one to come up asks the clipboard again.
    bar_up: bool,
    /// A long press on an empty line or note put the caret here and offered Paste. The bar goes
    /// when the caret moves, text is selected, or a finger lands elsewhere.
    paste_at: Option<crate::editor::core::Pos>,
    /// The check controls: where they painted, which one the finger is on, and the reader's state.
    check: CheckWiring,
    /// The check control the finger started on, for the whole of that touch: a finger that slides
    /// off stops looking pressed, and the touch still belongs to the layer until it lifts.
    check_touch: Option<super::CheckSpot>,
    /// Where that touch started, for the tap slop.
    check_origin: Option<Point<Pixels>>,
    _subs: Vec<Subscription>,
}

/// What the shell keeps: the layer of the open editor.
#[derive(Default)]
pub(crate) struct MobileUi {
    layer: Option<(EntityId, Entity<TouchLayer>)>,
    /// The Medium layout's library drawer is open.
    pub(crate) drawer: bool,
    /// Test recorder: soft-keyboard hide requests the shell made (the drawer taking the keys).
    /// The platform's own counter lives behind GPUI's window in the test platform, not in the app.
    #[cfg(test)]
    pub(crate) keyboard_hides: u32,
    /// Test recorder: soft-keyboard show requests (the palette asking for its field's IME when
    /// the drawer had taken it down). Same reason as [`Self::keyboard_hides`].
    #[cfg(test)]
    pub(crate) keyboard_requests: u32,
    #[cfg_attr(
        not(target_os = "android"),
        allow(dead_code, reason = "Android Back enablement cache (delu 0151)")
    )]
    /// Android Back enablement last pushed to the platform (delu 0151): `None` until the
    /// first sync, so install always sends once.
    pub(crate) back_enabled: Option<bool>,
    /// A predictive Back gesture in flight: the test platform has none of its own.
    #[cfg(test)]
    pub(crate) test_back_progress: Option<f32>,
    /// The drawer was open at the last frame: it opens onto the current note's row once.
    pub(crate) drawer_shown: bool,
    /// The drawer is in its first frame of opening.
    pub(crate) opening: bool,
    /// The editor and its selection when the drawer opened over a note; closing gives them back,
    /// with the focus (and on Android the IME).
    pub(crate) kept: Option<(gpui::EntityId, crate::editor::core::Selection)>,
    /// The drawer's own focus handle, made on its first open: the layer that borrows the
    /// keyboard, so closing gives it back to whoever had it (as a menu does).
    pub(crate) drawer_focus: Option<gpui::FocusHandle>,
    /// Whoever had the keys when the drawer opened: what `focus::give_back` returns them to.
    pub(crate) drawer_back: Option<gpui::FocusHandle>,
    /// Top of the current note's row in the notes list, from the last list built.
    pub(crate) active_y: Option<f32>,
    /// The phone library's notes list: only the rows in view are built (the sidebar's model
    /// supplies the rows). Created on the first phone frame; the list keeps its place.
    pub(crate) library_list: Option<gpui::ListState>,
    /// Rows the phone library built in its last frame (tests, devtools): the items in view (the
    /// first frame also measures the overdraw), never the library.
    pub(crate) library_built: Cell<usize>,
    /// The drawer's notes list: only the rows in view are built, so a settle frame (or the
    /// cold first open) never rebuilds and shapes the whole library. Created on the first
    /// drawer frame; the list keeps its place.
    pub(crate) drawer_list: Option<gpui::ListState>,
    /// Which row metrics `drawer_list` measured its items at (phone rows carry the mono
    /// sub-line, tablet rows do not): a switch re-measures instead of trusting stale heights.
    pub(crate) drawer_list_phone: Option<bool>,
    /// The current note's item index in the drawer list, from the last list built: opening
    /// reveals it when it sits below the first screen.
    pub(crate) drawer_active_ix: Option<usize>,
    /// Rows the drawer built in its last frame (tests): the items in view plus overdraw,
    /// never the library.
    pub(crate) drawer_built: Cell<usize>,
    /// Frames-rootcause: the drawer subtree has been built once off-edge at
    /// idle (its list measured, rows shaped, icons parsed), so the first real
    /// open hits warm caches. One-shot per window; see `Workspace::drawer_prewarm_due`.
    pub(crate) drawer_prewarmed: bool,
    /// The one-shot idle prewarm has been scheduled (its task may still be queued).
    pub(crate) drawer_prewarm_scheduled: bool,
    /// Build the drawer subtree off-edge on the next frame (the prewarm frame).
    pub(crate) drawer_prewarm: bool,
    /// The latest drawer-picked note waiting for its frame (see
    /// `Workspace::open_from_drawer`): a newer pick, or the drawer reopening, retires it.
    pub(crate) drawer_open_token: u64,
    /// The library list must go to its end once it has the new rows (the refused group's `Show`
    /// runs before the frame that lists them).
    pub(crate) library_to_end: bool,
    /// A rename has just started: the next drawer or library list brings its row into sight.
    pub(crate) reveal_rename: bool,
    /// The drawer's position and settle: a finger moves it, a tap flows it in or out with no
    /// bounce (`super::shell::DrawerFlow`).
    pub(crate) drawer_flow: super::shell::DrawerFlow,
    /// The touch start of the drawer's tracked pan. A raw listener keeps this across frames,
    /// so sliding the drawer off the start point cannot lose the gesture.
    pub(crate) drawer_pan: Option<gpui::Point<gpui::Pixels>>,
    /// Each library row of the drawer as last painted: (row id, its box). The drawer's one long-press
    /// listener asks which row the finger is on, and the `__delu.longPress()` probe asks the same.
    pub(crate) press_rows:
        std::rc::Rc<std::cell::RefCell<Vec<(String, gpui::Bounds<gpui::Pixels>)>>>,
    /// Where each check control painted last frame (the dock's pear pill, the toolbar's Delu
    /// mark), with its hitbox: a layer over it takes the press.
    pub(crate) check_dock: super::TouchTarget,
    pub(crate) check_toolbar: super::TouchTarget,
    /// The check control under the finger, or None. Both read it: the toolbar is drawn by the
    /// touch layer, the dock by the shell.
    pub(crate) check_press: Rc<Cell<Option<super::CheckSpot>>>,
    /// The reader's state, mirrored for the toolbar (see `Workspace::mobile_check_sync`).
    pub(crate) check_ui: Rc<Cell<super::CheckUi>>,
}

impl MobileUi {
    /// The touch layer is a view of its own: the reader state its toolbar draws lives in
    /// [`MobileUi`], so a change there is told to it (the check key's thinking face and dim).
    pub(crate) fn notify_layer(&self, cx: &mut Context<Workspace>) {
        if let Some((_, layer)) = &self.layer {
            layer.update(cx, |_, cx| cx.notify());
        }
    }

    /// The cells the touch layer holds, so a touch down can find the check controls and paint
    /// their press without reaching back into the shell.
    pub(crate) fn check_wiring(&self) -> CheckWiring {
        CheckWiring {
            dock: self.check_dock.clone(),
            toolbar: self.check_toolbar.clone(),
            press: self.check_press.clone(),
            ui: self.check_ui.clone(),
        }
    }
}

/// See [`MobileUi::check_wiring`].
pub(crate) struct CheckWiring {
    pub(crate) dock: super::TouchTarget,
    pub(crate) toolbar: super::TouchTarget,
    pub(crate) press: Rc<Cell<Option<super::CheckSpot>>>,
    pub(crate) ui: Rc<Cell<super::CheckUi>>,
}

impl TouchLayer {
    fn new(
        ws: WeakEntity<Workspace>,
        ed: Entity<Editor>,
        fields: [Entity<TextField>; 2],
        check: CheckWiring,
        cx: &mut Context<Self>,
    ) -> Self {
        // On a pointer the layer draws nothing that follows the caret's blink; under a finger it is
        // notified as before.
        let mut last = None;
        let mut subs = vec![cx.observe(&ed, move |_, ed, cx| {
            let key = ed.read(cx).follow_key();
            if last.replace(key) != Some(key) || super::env(cx).input.mode() == InputMode::Touch {
                cx.notify();
            }
        })];
        // the bar's undo and redo dim by the field being typed in
        subs.extend(fields.map(|field| {
            let mut last = None;
            cx.observe(&field, move |_, field, cx| {
                let ends = field.read(cx).history_ends();
                if last.replace(ends) != Some(ends) {
                    cx.notify();
                }
            })
        }));
        Self {
            ws,
            ed,
            format_open: false,
            link_open: false,
            drag: None,
            lifting: false,
            lift_at: None,
            lift_token: 0,
            dismissed: false,
            kbd: false,
            kb_toolbar_scroll: gpui::ScrollHandle::new(),
            geo: Rc::default(),
            clip: false,
            bar_up: false,
            paste_at: None,
            check,
            check_touch: None,
            check_origin: None,
            _subs: subs,
        }
    }

    /// A finger on a check control, tracked from the touch layer because GPUI delivers a tap as a
    /// down and an up on release: nothing would show in between. The first touch inside the dock's
    /// pear pill or the toolbar's Delu mark claims the touch, paints the control 1 px down (the
    /// design's press), and runs the check on release when the finger is still on it. Returns true
    /// while the touch is the check's, so the selection handles never see it.
    fn check_touch(
        &mut self,
        e: &TouchDragEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        /// The design's slop for a finger that means to tap (8 px, as long press uses).
        const SLOP: f32 = 8.;
        match e.phase {
            TouchPhase::Started => {
                // Only where the hit test still reaches the control: a sheet, a
                // dialog or the tour painted over it owns the press, and the
                // check under it must not run (the tour's Begin sat over Check me).
                let Some(spot) = super::CheckSpot::takes(
                    e.start_position,
                    [&self.check.dock, &self.check.toolbar],
                    window,
                ) else {
                    return false;
                };
                self.check_touch = Some(spot);
                self.check_origin = Some(e.start_position);
                self.set_check_press(Some(spot), cx);
                // the touch is the check's: no tap is synthesized, so the release runs it here
                window.prevent_default();
                cx.stop_propagation();
                true
            }
            TouchPhase::Moved => {
                if self.check_touch.is_none() {
                    return false;
                }
                let out = self
                    .check_origin
                    .is_none_or(|o| (e.position - o).magnitude() > f64::from(SLOP))
                    || super::CheckSpot::holds(e.position, [&self.check.dock, &self.check.toolbar])
                        .is_none();
                if out && self.check.press.get().is_some() {
                    self.set_check_press(None, cx);
                }
                true
            }
            TouchPhase::Ended => {
                let Some(spot) = self.check_touch.take() else {
                    return false;
                };
                let origin = self.check_origin.take();
                let stayed = origin.is_none_or(|o| (e.position - o).magnitude() <= f64::from(SLOP))
                    && super::CheckSpot::holds(e.position, [&self.check.dock, &self.check.toolbar])
                        == Some(spot);
                self.set_check_press(None, cx);
                if stayed {
                    self.action(spot, window, cx);
                }
                true
            }
            TouchPhase::Cancelled => {
                let ours = self.check_touch.take().is_some();
                self.check_origin = None;
                if ours {
                    self.set_check_press(None, cx);
                }
                ours
            }
        }
    }

    /// The check under the finger paints its press (or stops): the shared cell, then both views
    /// that draw the controls.
    fn set_check_press(&mut self, spot: Option<super::CheckSpot>, cx: &mut Context<Self>) {
        if self.check.press.replace(spot) == spot {
            return;
        }
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Run the check the finger picked: the toolbar's key, or the dock's pill. Neither sees a
    /// click (the touch was claimed), so both run here, as their own click would.
    fn action(&mut self, spot: super::CheckSpot, window: &mut Window, cx: &mut Context<Self>) {
        match spot {
            super::CheckSpot::Toolbar => self.press(ToolKey::CheckMe, window, cx),
            super::CheckSpot::Dock => {
                self.hide_keyboard(window, cx);
                let ws = self.ws.clone();
                cx.defer(move |cx| {
                    let _ = ws.update(cx, |w, cx| w.reader_check_me(cx));
                });
            }
        }
    }

    /// Highlight the selection (`note` false), or highlight it and open a margin note to write.
    /// Both are the reader's own actions (Cmd/Ctrl+Shift+Y and K), stored in the .delu sidecar.
    pub(crate) fn highlight(&mut self, note: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.ed.read(cx).touch_block_ranges().is_empty() {
            return;
        }
        let ws = self.ws.clone();
        // deferred: the workspace may be updating while this runs from its own action handler
        let (h, ed) = (window.window_handle(), self.ed.clone());
        // the action reads the selection, so it is collapsed only after the action has run
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, window, cx| {
                let _ = ws.update(cx, |w, cx| {
                    if note {
                        w.reader_margin_note(window, cx)
                    } else {
                        w.reader_highlight(window, cx)
                    }
                });
                ed.update(cx, |e, cx| e.touch_collapse(cx));
                if note {
                    // collapsing the selection hands focus back to the editor: the note field takes it again
                    let _ = ws.update(cx, |w, cx| {
                        let f = w.reader.note_field.focus_handle(cx);
                        window.focus(&f, cx);
                    });
                }
            });
        });
        self.format_open = false;
        self.link_open = false;
        cx.notify();
    }

    fn press(&mut self, key: ToolKey, window: &mut Window, cx: &mut Context<Self>) {
        let ed = self.ed.clone();
        match key {
            ToolKey::AddBlock => ed.update(cx, |e, cx| e.touch_add_block(window, cx)),
            ToolKey::WikiLink => ed.update(cx, |e, cx| e.open_note_link(window, cx)),
            ToolKey::TurnInto => ed.update(cx, |e, cx| e.touch_turn_into(cx)),
            ToolKey::Bold => window.dispatch_action(Box::new(k::Bold), cx),
            ToolKey::Italic => window.dispatch_action(Box::new(k::Italic), cx),
            ToolKey::Todo => window.dispatch_action(Box::new(k::TurnTodo), cx),
            ToolKey::Nest => window.dispatch_action(Box::new(k::Tab), cx),
            ToolKey::Unnest => window.dispatch_action(Box::new(k::ShiftTab), cx),
            ToolKey::MoveUp => window.dispatch_action(Box::new(k::MoveBlockUp), cx),
            ToolKey::MoveDown => window.dispatch_action(Box::new(k::MoveBlockDown), cx),
            ToolKey::Undo => self.step(true, window, cx),
            ToolKey::Redo => self.step(false, window, cx),
            ToolKey::CheckMe => {
                self.hide_keyboard(window, cx);
                let ws = self.ws.clone();
                cx.defer(move |cx| {
                    let _ = ws.update(cx, |w, cx| w.reader_check_me(cx));
                });
            }
            ToolKey::Done => self.done(window, cx),
            ToolKey::HideKeyboard => self.hide_keyboard(window, cx),
        }
        cx.notify();
    }

    fn hide_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.dismiss_virtual_keyboard();
        self.dismissed = true;
        cx.notify();
    }

    /// What the keys are writing, as the workspace says it ([`Workspace::writing`]).
    fn writing(&self, window: &Window, cx: &App) -> Option<Writing> {
        self.ws
            .upgrade()
            .and_then(|ws| ws.read(cx).writing(window, cx))
    }

    /// The field of your own note or of a reply, while the keys are in it.
    fn writing_field(&self, window: &Window, cx: &App) -> Option<Entity<TextField>> {
        let ws = self.ws.upgrade()?;
        let w = ws.read(cx);
        match w.writing(window, cx)? {
            Writing::OwnNote => Some(w.reader.note_field.clone()),
            Writing::Reply => Some(w.reader.reply_field.clone()),
            Writing::Note => None,
        }
    }

    /// The bar's undo (`back`) and redo: the field's own step while one is being typed in, never
    /// the note's behind it.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.writing_field(window, cx) {
            field.update(cx, |f, cx| {
                f.step(back, cx);
            });
        } else if back {
            window.dispatch_action(Box::new(k::Undo), cx);
        } else {
            window.dispatch_action(Box::new(k::Redo), cx);
        }
    }

    /// The bar's Done in your own note or a reply ([`Workspace::reader_done_writing`]).
    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (ws, layer, h) = (self.ws.clone(), cx.weak_entity(), window.window_handle());
        // deferred: what it saves tells this layer, which is being updated here
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, window, cx| {
                let left = ws.update(cx, |w, cx| w.reader_done_writing(window, cx));
                if left.unwrap_or(false) {
                    let _ = layer.update(cx, |l, cx| l.hide_keyboard(window, cx));
                }
            });
        });
    }

    fn bar_press(&mut self, item: BarItem, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            BarItem::Highlight => self.highlight(false, window, cx),
            BarItem::Note => self.highlight(true, window, cx),
            BarItem::Copy => window.dispatch_action(Box::new(k::Copy), cx),
            BarItem::CopyAll => {
                // The whole note, whatever is selected; the selection and scroll stay put
                // (copy_all touches neither, and confirms exactly as Copy does: silently).
                let ed = self.ed.clone();
                ed.update(cx, |e, cx| {
                    e.copy_all(cx);
                });
            }
            BarItem::Cut => window.dispatch_action(Box::new(k::Cut), cx),
            BarItem::Paste => {
                // The caret's Paste bar has done its work; the tap reads the clipboard.
                self.paste_at = None;
                window.dispatch_action(Box::new(k::Paste), cx)
            }
            BarItem::Bold => window.dispatch_action(Box::new(k::Bold), cx),
            BarItem::Italic => window.dispatch_action(Box::new(k::Italic), cx),
            BarItem::LinkWeb => window.dispatch_action(Box::new(k::Link), cx),
            BarItem::LinkNote => {
                let ed = self.ed.clone();
                ed.update(cx, |e, cx| e.open_note_link(window, cx));
            }
            BarItem::LinkStep => self.link_open = true,
            BarItem::Aa => {
                self.format_open = true;
                self.link_open = false;
            }
            BarItem::Back => {
                if self.link_open {
                    self.link_open = false;
                } else {
                    self.format_open = false;
                }
            }
            BarItem::AttachHere => {
                if let Some(ws) = self.ws.upgrade() {
                    let _ = ws.update(cx, |w, cx| w.reader_attach_pending(cx));
                }
            }
        }
        if !matches!(
            item,
            BarItem::Aa | BarItem::Back | BarItem::LinkStep | BarItem::Highlight | BarItem::Note
        ) {
            self.format_open = false;
            self.link_open = false;
        }
        cx.notify();
    }

    /// The library drawer is open over this layer: its own canvas owns every touch.
    fn drawer_open(&self, cx: &App) -> bool {
        self.ws
            .upgrade()
            .is_some_and(|ws| ws.read(cx).mobile.drawer)
    }

    /// Long press at `p`: selects the word and claims the gesture.
    fn long_press(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The drawer is modal: its own canvas owns long presses while it is open. Without this,
        // a row press selects a word in the note behind it and claims the gesture first.
        if self.drawer_open(cx) {
            return false;
        }
        if self.ed.read(cx).text_drag_active() {
            self.lifting = true;
            self.format_open = false;
            self.link_open = false;
            self.dismissed = false;
            cx.notify();
            return true;
        }
        let lifted = self.ed.update(cx, |e, cx| e.touch_lift_at(p, window, cx));
        if lifted {
            self.lifting = true;
            self.format_open = false;
            self.link_open = false;
            self.dismissed = false;
            cx.notify();
            return true;
        }
        self.lifting = false;
        self.paste_at = None;
        let ok = self
            .ed
            .update(cx, |e, cx| e.touch_select_word_at(p, window, cx));
        if ok {
            self.format_open = false;
            self.link_open = false;
            self.dismissed = false;
            self.clip = cx.clipboard_has_item();
            cx.notify();
            return ok;
        }
        // No word here (an empty note, an empty line, past the end of one): the caret goes
        // where the finger is, and with something on the clipboard the bar offers Paste, as
        // Android's own text menu does. Without, there is nothing to offer: the press is left to
        // whatever else wants it.
        if !cx.clipboard_has_item() {
            return false;
        }
        let at = self.ed.update(cx, |e, cx| e.touch_caret_at(p, window, cx));
        self.clip = at.is_some();
        self.paste_at = at;
        if at.is_some() {
            self.format_open = false;
            self.link_open = false;
            self.dismissed = false;
            cx.notify();
        }
        at.is_some()
    }

    fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(edge) = self.drag else { return };
        // The finger moved before the long press: this press is the handle's, not the text's.
        self.cancel_lift();
        // the finger is on the knob: aim at the text line the knob hangs from
        let aim = match edge {
            Edge::Start => point(p.x, p.y + px(selection::KNOB + 10.)),
            Edge::End => point(p.x, p.y - px(selection::KNOB + 10.)),
        };
        self.ed
            .update(cx, |e, cx| e.touch_drag_edge(edge == Edge::Start, aim, cx));
        cx.notify();
    }

    /// A press on the selected text inside a handle's 44 px square is both a handle and a lift
    /// candidate. A finger that stays still until the long press would fire lifts the run; one
    /// that moves first is the handle's (see [`Self::cancel_lift`]). The timer is the recognizer's
    /// own long-press delay, so the two agree.
    fn arm_lift(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.cancel_lift();
        self.lift_at = Some(at);
        let token = self.lift_token;
        let handle = window.window_handle();
        let delay = gpui::GestureTuning::default().long_press_duration;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |l, cx| {
                    if l.lift_token != token || l.lift_at.is_none() {
                        return;
                    }
                    let Some(at) = l.lift_at.take() else {
                        return;
                    };
                    let ed = l.ed.clone();
                    if ed.update(cx, |ed, cx| ed.touch_lift_at(at, window, cx)) {
                        // The run is lifted: the handle this press claimed lets go, and the
                        // finger now moves the text.
                        l.drag = None;
                        l.lifting = true;
                        l.format_open = false;
                        l.link_open = false;
                        l.dismissed = false;
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// This press is no longer a lift candidate: it moved (the handle has it), ended, or another
    /// touch took over.
    fn cancel_lift(&mut self) {
        self.lift_at = None;
        self.lift_token = self.lift_token.wrapping_add(1);
    }
}

pub(crate) fn bar_item(
    item: BarItem,
    press: &Rc<dyn Fn(BarItem, &mut Window, &mut App)>,
    n: usize,
    tight: BarTight,
) -> AnyElement {
    let p = press.clone();
    let mut d = div()
        .id(("selbar", n))
        .flex_none()
        .h(px(selection::BAR_H))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .cursor_pointer()
        .text_color(delu::color(Token::Ink))
        // some show a glyph alone, so each says what it does
        .aria_label(match item {
            BarItem::Highlight => "Highlight",
            BarItem::Note => "Note",
            BarItem::Copy => "Copy",
            BarItem::CopyAll => "Copy all",
            BarItem::Cut => "Cut",
            BarItem::Paste => "Paste",
            BarItem::Bold => "Bold",
            BarItem::Italic => "Italic",
            BarItem::LinkStep => "Link",
            BarItem::LinkNote => "Link to a note",
            BarItem::LinkWeb => "Link to a website",
            BarItem::Aa => "Format",
            BarItem::Back => "Back",
            BarItem::AttachHere => "Attach here",
        })
        .on_click(move |_, w, cx| p(item, w, cx));
    let ico = |name: &str| crate::design::icon(name, 18., delu::color(Token::Ink));
    let name = match item {
        BarItem::Highlight => "selbar-highlight",
        BarItem::Note => "selbar-note",
        BarItem::Copy => "selbar-copy",
        BarItem::CopyAll => "selbar-copy-all",
        BarItem::Cut => "selbar-cut",
        BarItem::Paste => "selbar-paste",
        BarItem::Bold => "selbar-bold",
        BarItem::Italic => "selbar-italic",
        BarItem::LinkStep => "selbar-link",
        BarItem::LinkNote => "selbar-link-note",
        BarItem::LinkWeb => "selbar-link-web",
        BarItem::Aa => "selbar-aa",
        BarItem::Back => "selbar-back",
        BarItem::AttachHere => "selbar-attach-here",
    };
    d = d.debug_selector(move || name.to_owned());
    let pad = px(if tight == BarTight::Squeezed {
        selection::SQUEEZED_PAD_W
    } else {
        selection::PAD_W
    });
    d = match item {
        BarItem::Highlight => d
            .px(px(if tight == BarTight::Roomy { 11. } else { 12. }))
            .child(
                div()
                    .size(px(24.))
                    .rounded(px(7.))
                    .bg(delu::color(Token::Hl))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::design::icon(
                        "marker",
                        16.,
                        delu::color(Token::HlInk),
                    )),
            )
            .children((tight == BarTight::Roomy).then_some("Highlight")),
        BarItem::Note => {
            if matches!(tight, BarTight::Minimum | BarTight::Squeezed) {
                d.w(px(selection::MINIMUM_NOTE_W)).child(ico("note-bubble"))
            } else {
                d.px(pad).child(ico("note-bubble")).child("Note")
            }
        }
        BarItem::Copy => d.min_w(px(48.)).px(pad).child("Copy"),
        BarItem::CopyAll => d.px(pad).child("Copy all"),
        BarItem::Cut => d.min_w(px(48.)).px(pad).child("Cut"),
        BarItem::Paste => d.min_w(px(48.)).px(pad).child("Paste"),
        BarItem::Bold => d
            .w(px(if tight == BarTight::Roomy {
                44.
            } else {
                selection::TIGHT_ICON_W
            }))
            .font_weight(gpui::FontWeight::BOLD)
            .text_size(px(17.))
            .child("B"),
        BarItem::Italic => d
            .w(px(if tight == BarTight::Roomy {
                44.
            } else {
                selection::TIGHT_ICON_W
            }))
            .font_family(crate::theme::PROSE_FONT)
            .italic()
            .text_size(px(19.))
            .child("I"),
        BarItem::LinkStep => {
            if tight == BarTight::Roomy {
                d.px(px(11.)).child("Link")
            } else {
                d.w(px(selection::TIGHT_ICON_W)).child(ico("link-chain"))
            }
        }
        BarItem::LinkNote => link_kind(d, pad, tight, "Link to a note"),
        BarItem::LinkWeb => link_kind(d, pad, tight, "Link to a website"),
        BarItem::Aa => d
            .w(px(match tight {
                BarTight::Roomy => 44.,
                _ => selection::TIGHT_AA_W,
            }))
            .font_weight(gpui::FontWeight::BOLD)
            .text_size(px(16.))
            .child("Aa"),
        BarItem::Back => d.w(px(44.)).child(ico("chevron-left")),
        BarItem::AttachHere => d.px(px(11.)).child("Attach here"),
    };
    d.into_any_element()
}

/// One of the link step's two labels. A squeezed bar lets it give way and take a second line.
fn link_kind<E: Styled + ParentElement>(
    d: E,
    pad: Pixels,
    tight: BarTight,
    words: &'static str,
) -> E {
    let d = d.px(pad);
    if tight != BarTight::Squeezed {
        return d.child(words);
    }
    // GPUI measures a text's least width as its whole line: the box round it has to be told it
    // may be narrower, and the text to take that width
    d.flex_shrink(1.)
        .min_w_0()
        .whitespace_normal()
        .line_height(gpui::relative(1.15))
        .child(div().w_full().text_center().child(words))
}

/// The selection bar's surface around its items, at (`x`, `y`), no wider than `max_w`.
pub(crate) fn bar(items: Vec<AnyElement>, x: f32, y: f32, max_w: f32) -> impl IntoElement {
    div()
        .id("selection-bar")
        .debug_selector(|| "selection-bar".into())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .absolute()
        .left(px(x))
        .top(px(y))
        .max_w(px(max_w))
        .h(px(selection::BAR_H))
        .px(px(4.))
        .flex()
        .items_center()
        .bg(delu::color(Token::Raised))
        .border_1()
        .border_color(delu::color(Token::Rule2))
        .rounded(px(14.))
        .shadow(crate::design::shadow::popover())
        .font_family(crate::theme::UI_FONT)
        .text_size(px(14.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .children(items)
}

/// A bar's items for a demo or still (no live press handler).
#[cfg_attr(
    all(target_family = "wasm", not(feature = "dev-seed"), not(test)),
    expect(
        dead_code,
        reason = "web-only: a demo or still's bar items; the demo ships only in dev-seed web builds (A12-10)"
    )
)]
pub(crate) fn bar_items(
    slots: &[BarSlot],
    press: Rc<dyn Fn(BarItem, &mut Window, &mut App)>,
    tight: BarTight,
) -> Vec<AnyElement> {
    slots
        .iter()
        .enumerate()
        .map(|(n, s)| match s {
            BarSlot::Item(i) => bar_item(*i, &press, n, tight),
            BarSlot::Sep => div()
                .flex_none()
                .w(px(1.))
                .h(px(22.))
                .mx(px(2.))
                .bg(delu::color(Token::Rule2))
                .into_any_element(),
        })
        .collect()
}

impl Render for TouchLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // a hidden toolbar must not keep last frame's key box: the canvas below sets it when drawn
        self.check.toolbar.clear();
        // The Connections sheet is modal over the note (like the drawer): this layer's
        // full-window root would claim its header taps first (F6, device-verified), so
        // the layer draws nothing while the sheet is open.
        #[cfg(any(target_family = "wasm", target_os = "android", test))]
        {
            let sheet_open = self.ws.upgrade().is_some_and(|ws| {
                let w = ws.read(cx);
                w.gx.note_connections && w.gx_panel_is_sheet(window)
            });
            if sheet_open {
                return div();
            }
        }
        let env: Env = super::env(cx);
        let touch = env.input.mode() == InputMode::Touch;
        let this = cx.entity();
        let vis: Bounds<Pixels> = window.fully_visible_bounds();
        let (vw, _) = env.size;
        // Everything here is placed in the window's coordinates (the page's measured bounds).
        let content = crate::window_frame::content(window);
        let mut root =
            crate::window_frame::window_space(div(), window).font_family(crate::theme::UI_FONT);

        // Listeners: long press, handle drags (finger and mouse). They claim only what is theirs.
        // A lifted run hides both handles and bar: the tinted carried range is the selection
        // while it moves (QA X4/F8: they covered the word the press had to hit).
        let ed = self.ed.read(cx);
        let selecting = touch
            && !ed.core.sel.is_collapsed()
            && !ed.text_drag_is_moving()
            && !self.drawer_open(cx);
        let geo = if selecting { self.geo.get() } else { None };
        // A selection taller than the viewport has one end off-screen (uncached): its knob
        // is None and only the in-view handle draws.
        let knobs = geo.map(|g| {
            let f = |p: Point<Pixels>| (f32::from(p.x), f32::from(p.y));
            (
                g.start
                    .map(|s| selection::knob_centre_start((f(s.0), f32::from(s.1)))),
                g.end
                    .map(|e| selection::knob_centre_end((f(e.0), f32::from(e.1)))),
            )
        });
        let (t, geo_cell, ed) = (this.clone(), self.geo.clone(), self.ed.clone());
        root = root.child(
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    // after the editor has painted, its layout is there to measure
                    let now = if touch {
                        ed.read(cx).touch_geometry()
                    } else {
                        None
                    };
                    if now != geo_cell.get() {
                        geo_cell.set(now);
                        // The knobs and bar were drawn from the ends this paint just replaced.
                        // `Window::refresh` does nothing while the window is drawing, so ask for
                        // the frame that draws them at the new ends (item 3 of the phone QA:
                        // they stayed on the word the selection started from).
                        cx.notify(t.entity_id());
                    }
                    // The nearer knob wins when both squares overlap: a two-letter word's do.
                    let hit = move |p: Point<Pixels>| -> Option<Edge> {
                        let k = knobs?;
                        let q = (f32::from(p.x), f32::from(p.y));
                        let d =
                            |c: (f32, f32)| (q.0 - c.0) * (q.0 - c.0) + (q.1 - c.1) * (q.1 - c.1);
                        let hs = k.0.is_some_and(|c| selection::handle_hit(q, c));
                        let he = k.1.is_some_and(|c| selection::handle_hit(q, c));
                        match (hs, he) {
                            (true, true) => {
                                if d(k.0.expect("start knob hit")) <= d(k.1.expect("end knob hit"))
                                {
                                    Some(Edge::Start)
                                } else {
                                    Some(Edge::End)
                                }
                            }
                            (true, false) => Some(Edge::Start),
                            (false, true) => Some(Edge::End),
                            (false, false) => None,
                        }
                    };
                    let tt = t.clone();
                    window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                        if !phase.bubble() {
                            return;
                        }
                        match e.phase {
                            TouchPhase::Started => {
                                if tt.update(cx, |l, cx| l.long_press(e.position, window, cx)) {
                                    window.capture_long_press(&tt);
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            }
                            TouchPhase::Moved if window.has_long_press_capture(&tt) => {
                                let (p, ed, lifting) =
                                    (e.position, tt.read(cx).ed.clone(), tt.read(cx).lifting);
                                ed.update(cx, |ed, cx| {
                                    if lifting {
                                        ed.text_drag_move(p, true, window, cx)
                                    } else {
                                        ed.touch_extend_to(p, cx)
                                    }
                                });
                            }
                            TouchPhase::Ended | TouchPhase::Cancelled
                                if window.has_long_press_capture(&tt) =>
                            {
                                let (p, ed, lifting) =
                                    (e.position, tt.read(cx).ed.clone(), tt.read(cx).lifting);
                                tt.update(cx, |l, _| l.lifting = false);
                                ed.update(cx, |ed, cx| {
                                    if lifting {
                                        if e.phase == TouchPhase::Ended {
                                            ed.drop_text_drag(Some(p), window, cx);
                                        } else {
                                            ed.cancel_text_drag(window, cx);
                                        }
                                    } else {
                                        // The word-extend drag ended: stop its autoscroll.
                                        ed.touch_sel_drag_end(cx);
                                    }
                                });
                            }
                            _ => {}
                        }
                    });
                    let tt = t.clone();
                    window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                        if !phase.bubble() || tt.read(cx).drawer_open(cx) {
                            return;
                        }
                        if tt.update(cx, |l, cx| l.check_touch(e, window, cx)) {
                            return;
                        }
                        match e.phase {
                            TouchPhase::Started => {
                                if let Some(edge) = hit(e.start_position) {
                                    // A finger on the selected text itself is both: still, it
                                    // lifts the run at the long press; moving first, it drags
                                    // the handle. On the knob or off the text is the handle
                                    // at once (44 px target kept).
                                    let q = (
                                        f32::from(e.start_position.x),
                                        f32::from(e.start_position.y),
                                    );
                                    let centre = match (edge, knobs) {
                                        (Edge::Start, Some((Some(c), _))) => Some(c),
                                        (Edge::End, Some((_, Some(c)))) => Some(c),
                                        _ => None,
                                    };
                                    let on_text = ed.read(cx).touch_on_selection(e.start_position);
                                    let on_knob = centre.is_some_and(|c| selection::knob_hit(q, c));
                                    let lift = on_text && !on_knob;
                                    let at = e.start_position;
                                    tt.update(cx, |l, cx| {
                                        l.drag = Some(edge);
                                        if lift {
                                            l.arm_lift(at, window, cx);
                                        } else {
                                            l.cancel_lift();
                                        }
                                    });
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            }
                            TouchPhase::Moved => {
                                let (lifting, lift_at, dragging) = {
                                    let l = tt.read(cx);
                                    (l.lifting, l.lift_at, l.drag.is_some())
                                };
                                if lifting {
                                    // The run is up: the finger moves it, as after any long press.
                                    let ed = tt.read(cx).ed.clone();
                                    let p = e.position;
                                    ed.update(cx, |ed, cx| ed.text_drag_move(p, true, window, cx));
                                    tt.update(cx, |_, cx| cx.notify());
                                } else if let Some(start) = lift_at {
                                    // A lift is armed (the press is on the selected text). A real
                                    // finger is never still, and once the drag is claimed the
                                    // recognizer sends every move without its slop: a pixel of
                                    // jitter would otherwise take the handle. Inside the slop
                                    // this is still the long press's press — no handle movement,
                                    // no cancel; past it, the handle takes over from here.
                                    let slop = f32::from(gpui::GestureTuning::default().touch_slop);
                                    if (e.position - start).magnitude() > f64::from(slop) {
                                        tt.update(cx, |l, cx| l.drag_to(e.position, cx));
                                    }
                                } else {
                                    tt.update(cx, |l, cx| l.drag_to(e.position, cx));
                                }
                                // Only a drag this layer is actually handling
                                // stops the event: an unclaimed move belongs
                                // to whatever claimed the press (the History
                                // scrubber's track, a slider), not to the
                                // selection handles.
                                if lifting || lift_at.is_some() || dragging {
                                    cx.stop_propagation();
                                }
                            }
                            _ => {
                                tt.update(cx, |l, cx| {
                                    l.cancel_lift();
                                    let lifting = std::mem::replace(&mut l.lifting, false);
                                    l.drag = None;
                                    if lifting {
                                        let ed = l.ed.clone();
                                        let p = e.position;
                                        ed.update(cx, |ed, cx| {
                                            if e.phase == TouchPhase::Ended {
                                                ed.drop_text_drag(Some(p), window, cx)
                                            } else {
                                                ed.cancel_text_drag(window, cx)
                                            }
                                        });
                                        cx.notify();
                                    } else {
                                        // A handle drag ended: stop its autoscroll.
                                        let ed = l.ed.clone();
                                        ed.update(cx, |ed, cx| ed.touch_sel_drag_end(cx));
                                    }
                                });
                            }
                        }
                    });
                    // the same drag with a mouse
                    let tt = t.clone();
                    window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                        if !phase.bubble()
                            || e.button != MouseButton::Left
                            || tt.read(cx).drawer_open(cx)
                        {
                            return;
                        }
                        if let Some(edge) = hit(e.position) {
                            tt.update(cx, |l, _| l.drag = Some(edge));
                            cx.stop_propagation();
                        } else {
                            tt.update(cx, |l, cx| {
                                l.format_open = false;
                                l.link_open = false;
                                l.dismissed = false;
                                l.paste_at = None;
                                cx.notify();
                            });
                        }
                    });
                    let tt = t.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if !phase.bubble() || tt.read(cx).drawer_open(cx) {
                            return;
                        }
                        if tt.read(cx).drag.is_some() && e.dragging() {
                            tt.update(cx, |l, cx| l.drag_to(e.position, cx));
                            cx.stop_propagation();
                        }
                    });
                    let tt = t.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase.bubble() && !tt.read(cx).drawer_open(cx) {
                            tt.update(cx, |l, cx| {
                                l.drag = None;
                                let ed = l.ed.clone();
                                ed.update(cx, |ed, cx| ed.touch_sel_drag_end(cx));
                            });
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        );

        // The selection: the handles that are in view, and the bar. A taller-than-viewport
        // selection reports only its in-view end; the bar then places from the view's edge
        // on the missing side and pins inside (place_bar's neither-side-fits path).
        if let (Some(g), Some(k)) = (geo, knobs) {
            let vp = self.ed.read(cx).page.viewport_bounds();
            let view_bottom =
                f32::from(vp.bottom()).min(f32::from(content.top()) + env.size.1 - env.keyboard);
            let caret = delu::color(Token::Caret);
            let handle =
                |c: (f32, f32), stem_x: f32, stem_top: f32, stem_h: f32, id: &'static str| {
                    [
                        div()
                            .absolute()
                            .left(px(stem_x - 1.))
                            .top(px(stem_top))
                            .w(px(selection::STEM))
                            .h(px(stem_h))
                            .bg(caret)
                            .into_any_element(),
                        div()
                            .id(id)
                            .debug_selector(|| id.to_owned())
                            .absolute()
                            .left(px(c.0 - selection::HANDLE_HIT / 2.))
                            .top(px(c.1 - selection::HANDLE_HIT / 2.))
                            .size(px(selection::HANDLE_HIT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(selection::KNOB)).rounded_full().bg(caret))
                            .into_any_element(),
                    ]
                };
            if let (Some(s), Some(c)) = (g.start, k.0) {
                root = root.children(handle(
                    c,
                    f32::from(s.0.x),
                    f32::from(s.0.y),
                    f32::from(s.1),
                    "hs",
                ));
            }
            if let (Some(e), Some(c)) = (g.end, k.1) {
                root = root.children(handle(
                    c,
                    f32::from(e.0.x),
                    f32::from(e.0.y),
                    f32::from(e.1),
                    "he",
                ));
            }
            let attach_armed = self
                .ws
                .upgrade()
                .is_some_and(|ws| !ws.read(cx).reader.reattach_pending.is_empty());
            // The clipboard is asked when a bar comes up, not every frame.
            if !self.bar_up {
                self.bar_up = true;
                self.clip = cx.clipboard_has_item();
            }
            let mut slots =
                selection::bar_slots(self.format_open, self.link_open, attach_armed, self.clip);
            // Paste is the first thing to go where the closed bar cannot hold it, even
            // with Highlight and Note at their marks (a 320 px phone).
            if self.clip && selection::fit(&slots, vw).0 > vw - 2. * selection::EDGE {
                slots = selection::bar_slots(self.format_open, self.link_open, attach_armed, false);
            }
            if self.ed.read(cx).touch_selection_is_title_only() {
                // Highlight and Note would do nothing on a title-only selection (they act
                // on body blocks); do not offer dead controls. Copy, Copy all and Aa stay.
                slots.retain(|s| {
                    !matches!(
                        s,
                        selection::BarSlot::Item(BarItem::Highlight | BarItem::Note)
                    )
                });
                while matches!(slots.first(), Some(selection::BarSlot::Sep)) {
                    slots.remove(0);
                }
            }
            let (w, tight) = selection::fit(&slots, vw);
            // The bar's bounds: the editor's own viewport (below the phone top bar,
            // above the dock), its bottom cut at the on-screen keyboard when one is
            // up, and horizontally the text column when the bar fits there. The window
            // edges are not the bounds: against them the bar covered the top bar.
            let (col_left, col_right) = self.ed.read(cx).text_column();
            let (left, right) = if col_right - col_left >= w + 2. * selection::EDGE {
                (col_left, col_right)
            } else {
                (f32::from(vp.left()), f32::from(vp.right()))
            };
            // Missing ends place from the view's edge: the selection runs off that side.
            let sy = g.start.map_or(f32::from(vp.top()), |s| f32::from(s.0.y));
            let ey = g.end.map_or(view_bottom, |e| f32::from(e.0.y));
            let elh = g.end.map_or(0., |e| f32::from(e.1));
            let mid = match (g.start, g.end) {
                (Some(s), Some(e)) if (f32::from(s.0.y) - f32::from(e.0.y)).abs() < 1. => {
                    (f32::from(s.0.x) + f32::from(e.0.x)) / 2.
                }
                _ => (left + right) / 2.,
            };
            let head_y = {
                let ed = self.ed.read(cx);
                let (a, _) = ed.core.ordered();
                if ed.core.sel.head == a { sy } else { ey }
            };
            let place = selection::place_bar(
                sy,
                ey + elh + selection::KNOB + 2.,
                head_y,
                mid,
                w,
                selection::BAR_H,
                selection::BAR_GAP,
                selection::BarView {
                    left,
                    right,
                    top: f32::from(vp.top()),
                    bottom: view_bottom,
                },
            );
            let t = this.clone();
            let press: Rc<dyn Fn(BarItem, &mut Window, &mut App)> =
                Rc::new(move |i, window, cx| {
                    t.update(cx, |l, cx| l.bar_press(i, window, cx));
                });
            let items = slots.iter().enumerate().map(|(n, s)| match s {
                BarSlot::Item(i) => bar_item(*i, &press, n, tight),
                BarSlot::Sep => div()
                    .flex_none()
                    .w(px(1.))
                    .h(px(22.))
                    .mx(px(2.))
                    .bg(delu::color(Token::Rule2))
                    .into_any_element(),
            });
            let max_w = vw - 2. * selection::EDGE;
            root = root.child(bar(items.collect(), place.x, place.y, max_w));
        } else {
            self.bar_up = false;
            // A caret with nothing selected: Paste, when a long press on an empty line asked for it.
            if let Some(at) = self.paste_at {
                let (still, caret) = {
                    let ed = self.ed.read(cx);
                    (
                        ed.core.sel.is_collapsed() && ed.core.sel.head == at,
                        ed.touch_caret_point(),
                    )
                };
                if !still {
                    self.paste_at = None;
                } else if let Some((c, lh)) = caret {
                    let vp = self.ed.read(cx).page.viewport_bounds();
                    let view_bottom = f32::from(vp.bottom())
                        .min(f32::from(content.top()) + env.size.1 - env.keyboard);
                    let slots = selection::caret_slots();
                    let (w, tight) = selection::fit(&slots, vw);
                    let (col_left, col_right) = self.ed.read(cx).text_column();
                    let (left, right) = if col_right - col_left >= w + 2. * selection::EDGE {
                        (col_left, col_right)
                    } else {
                        (f32::from(vp.left()), f32::from(vp.right()))
                    };
                    let (y, x) = (f32::from(c.y), f32::from(c.x));
                    let place = selection::place_bar(
                        y,
                        y + f32::from(lh) + selection::KNOB + 2.,
                        y,
                        x,
                        w,
                        selection::BAR_H,
                        selection::BAR_GAP,
                        selection::BarView {
                            left,
                            right,
                            top: f32::from(vp.top()),
                            bottom: view_bottom,
                        },
                    );
                    let t = this.clone();
                    let press: Rc<dyn Fn(BarItem, &mut Window, &mut App)> =
                        Rc::new(move |i, window, cx| {
                            t.update(cx, |l, cx| l.bar_press(i, window, cx));
                        });
                    let items = slots.iter().enumerate().filter_map(|(n, s)| match s {
                        BarSlot::Item(i) => Some(bar_item(*i, &press, n, tight)),
                        BarSlot::Sep => None,
                    });
                    let max_w = vw - 2. * selection::EDGE;
                    root = root.child(bar(items.collect(), place.x, place.y, max_w));
                }
            }
        }

        // The keyboard toolbar, on the bottom of what is visible, and the note being written above it.
        let writing = self.writing(window, cx);
        // the toolbar rides on the on-screen keyboard: with none up (a hardware keyboard, a desktop browser) there is nothing to sit on
        let kbd = env.input.soft_keyboard();
        // "Hide keyboard" keeps it away until the keyboard is shown again, which is the next tap
        // in the text (design-notes 11.8). QA 59: nothing cleared it before, so the toolbar never
        // came back after that key without reopening the note.
        if kbd && !self.kbd {
            self.dismissed = false;
        }
        self.kbd = kbd;
        let show_tb = !self.dismissed && env.input.keyboard_toolbar(writing.is_some()) && kbd;
        // `?kbd=` stands in for a keyboard the browser does not raise: ride on it as well
        let bottom_y =
            f32::from(vis.bottom()).min(f32::from(content.top()) + env.size.1 - env.keyboard);
        if show_tb {
            let t = this.clone();
            let mode = match writing {
                Some(Writing::OwnNote | Writing::Reply) => ToolbarMode::Reduced,
                Some(Writing::Note) | None => ToolbarMode::Full,
            };
            let press: Rc<dyn Fn(ToolKey, &mut Window, &mut App)> =
                Rc::new(move |k, window, cx| {
                    t.update(cx, |l, cx| l.press(k, window, cx));
                });
            let check = toolbar::CheckKey {
                ui: self.check.ui.get(),
                pressed: self.check.press.get() == Some(super::CheckSpot::Toolbar),
                paint: Some(self.check.toolbar.clone()),
            };
            // what has nothing to take back, or nothing to put again, draws dim
            let dim: Vec<ToolKey> = match self.writing_field(window, cx) {
                Some(field) => {
                    let (undo, redo) = field.read(cx).history_ends();
                    [(!undo, ToolKey::Undo), (!redo, ToolKey::Redo)]
                        .into_iter()
                        .filter_map(|(none, key)| none.then_some(key))
                        .collect()
                }
                None if self.ed.read(cx).core.can_undo() => Vec::new(),
                None => vec![ToolKey::Undo],
            };
            let safe = super::insets::safe();
            let bar = div()
                .absolute()
                .left(content.left())
                .w(content.size.width)
                .top(px(toolbar::top_for(bottom_y)))
                .child(toolbar::toolbar(
                    mode,
                    f32::from(content.size.width) - safe.left - safe.right,
                    &dim,
                    check,
                    press,
                    self.kb_toolbar_scroll.clone(),
                ));
            root = match mode {
                // over the reply's sheet, which is drawn above this layer and would shade it
                ToolbarMode::Reduced => root.child(deferred(bar).with_priority(6)),
                ToolbarMode::Full => root.child(bar),
            };
        }
        root
    }
}

impl Workspace {
    /// The touch layer for the open editor (hook: the root render places it). With the library
    /// drawer open the layer is not in the window at all: on Android its whole-window view sits
    /// over the drawer and swallows the touch clicks the drawer's own buttons need.
    pub(crate) fn mobile_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.mobile.drawer {
            return None;
        }
        let ed = self.editor.clone()?;
        let id = ed.entity_id();
        if self.mobile.layer.as_ref().is_none_or(|(i, _)| *i != id) {
            // a finger that was on the old layer's check is gone with it
            self.mobile.check_press.set(None);
            let ws = cx.entity().downgrade();
            let check = self.mobile.check_wiring();
            let fields = [
                self.reader.note_field.clone(),
                self.reader.reply_field.clone(),
            ];
            let layer = cx.new(|cx| TouchLayer::new(ws, ed, fields, check, cx));
            self.mobile.layer = Some((id, layer));
        }
        self.mobile.layer.as_ref().map(|(_, l)| {
            gpui::AnyView::from(l.clone())
                .cached(
                    gpui::StyleRefinement::default()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0(),
                )
                .into_any_element()
        })
    }
    /// A long press at `p` (the browser's `__delu.longPress()` debug API): over an open drawer, the
    /// row there, as a finger's long press does (its menu); otherwise the word under it, as the
    /// editor's own touch layer does.
    #[cfg(all(target_family = "wasm", feature = "debug-api"))]
    pub(crate) fn mobile_long_press(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mobile.drawer {
            let id = self
                .mobile
                .press_rows
                .borrow()
                .iter()
                .find(|(_, r)| r.contains(&p))
                .map(|(id, _)| id.clone());
            if let Some(id) = id {
                self.open_touch_row_menu_at(&id, p, gpui::Anchor::TopLeft, false, window, cx);
                return true;
            }
        }
        self.mobile
            .layer
            .clone()
            .is_some_and(|(_, l)| l.update(cx, |l, cx| l.long_press(p, window, cx)))
    }
}
