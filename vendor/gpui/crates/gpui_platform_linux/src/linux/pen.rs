//! Pen tool state for Wayland `zwp_tablet_tool_v2`, mapped to GPUI mouse
//! events.
//!
//! delu: 0159 linux-pen. A pen is precise, so it becomes mouse input, not
//! raw touch: motion is `MouseMove` (hover, or dragging while the tip or a
//! barrel button is down), tip down/up is the left button, barrel buttons
//! (evdev 331/332) are the right button. Pressure is ignored in v1 and
//! eraser tools are ignored entirely. This is the pure state machine; the
//! Wayland client translates actions into `PlatformInput`s. Bounded by the
//! live tools (a seat has a handful), freed on `removed`/proximity-out.

use gpui::{MouseButton, Pixels, Point};
use gpui_util::collections::FxHashMap;

/// One resolved pen gesture, ready to become a mouse event at `position`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PenAction {
    /// Hover or drag motion; `pressed` is the button a drag carries.
    Move {
        position: Point<Pixels>,
        pressed: Option<MouseButton>,
    },
    /// Tip (left) or barrel (right) pressed.
    Down {
        button: MouseButton,
        position: Point<Pixels>,
    },
    /// Tip (left) or barrel (right) released.
    Up {
        button: MouseButton,
        position: Point<Pixels>,
    },
}

/// Per-tool state. `window` is the routing value the tool gained proximity
/// on (`None` until `proximity_in`, which in tablet-v2 carries no
/// position — the motion events that follow it do).
struct PenTool<V> {
    window: Option<V>,
    position: Point<Pixels>,
    tip_down: bool,
    barrel_down: bool,
    eraser: bool,
}

impl<V> Default for PenTool<V> {
    fn default() -> Self {
        Self {
            window: None,
            position: Point::default(),
            tip_down: false,
            barrel_down: false,
            eraser: false,
        }
    }
}

/// Live pen tools by their protocol object id.
pub(crate) struct PenTracker<K, V> {
    tools: FxHashMap<K, PenTool<V>>,
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> PenTracker<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            tools: FxHashMap::default(),
        }
    }

    /// A tool appeared on the seat.
    pub(crate) fn tool_added(&mut self, key: K) {
        self.tools.entry(key).or_default();
    }

    /// The tool's declared type arrived. Returns a release if an eraser
    /// declaration lands while a button is (unexpectedly) still down, so
    /// no press can stick.
    pub(crate) fn set_type(&mut self, key: &K, eraser: bool) -> Option<(V, PenAction)> {
        let tool = self.tool(key);
        tool.eraser = eraser;
        if eraser { self.release_held(key) } else { None }
    }

    /// The tool entered proximity over `window`.
    pub(crate) fn proximity_in(&mut self, key: &K, window: V) {
        self.tool(key).window = Some(window);
    }

    /// The tool left proximity (or was removed): releases any held button
    /// so a press cannot stick, and forgets the tool.
    pub(crate) fn proximity_out(&mut self, key: &K) -> Vec<(V, PenAction)> {
        self.forget(key)
    }

    /// The tool was removed by the compositor.
    pub(crate) fn removed(&mut self, key: &K) -> Vec<(V, PenAction)> {
        self.forget(key)
    }

    /// Motion to `position`. Ignored for eraser tools and before the tool
    /// has proximity on a window.
    pub(crate) fn motion(&mut self, key: &K, position: Point<Pixels>) -> Option<(V, PenAction)> {
        let tool = self.tool(key);
        tool.position = position;
        let window = tool.window.clone()?;
        if tool.eraser {
            return None;
        }
        let pressed = if tool.tip_down {
            Some(MouseButton::Left)
        } else if tool.barrel_down {
            Some(MouseButton::Right)
        } else {
            None
        };
        Some((window, PenAction::Move { position, pressed }))
    }

    /// Tip touched down.
    pub(crate) fn tip_down(&mut self, key: &K) -> Option<(V, PenAction)> {
        let tool = self.tool(key);
        if tool.eraser || tool.tip_down {
            return None;
        }
        tool.tip_down = true;
        let window = tool.window.clone()?;
        Some((
            window,
            PenAction::Down {
                button: MouseButton::Left,
                position: tool.position,
            },
        ))
    }

    /// Tip lifted.
    pub(crate) fn tip_up(&mut self, key: &K) -> Option<(V, PenAction)> {
        let tool = self.tool(key);
        if tool.eraser || !tool.tip_down {
            return None;
        }
        tool.tip_down = false;
        let window = tool.window.clone()?;
        Some((
            window,
            PenAction::Up {
                button: MouseButton::Left,
                position: tool.position,
            },
        ))
    }

    /// A barrel button (evdev 331 `BTN_STYLUS` / 332 `BTN_STYLUS2`): the
    /// right button. Every other button code is ignored.
    pub(crate) fn button(&mut self, key: &K, code: u32, pressed: bool) -> Option<(V, PenAction)> {
        if code != 331 && code != 332 {
            return None;
        }
        let tool = self.tool(key);
        if tool.eraser || tool.barrel_down == pressed {
            return None;
        }
        tool.barrel_down = pressed;
        let window = tool.window.clone()?;
        Some((
            window,
            if pressed {
                PenAction::Down {
                    button: MouseButton::Right,
                    position: tool.position,
                }
            } else {
                PenAction::Up {
                    button: MouseButton::Right,
                    position: tool.position,
                }
            },
        ))
    }

    /// Releases buttons held by tools on `window` (the window is going
    /// away) and clears their routing; the tools themselves survive for a
    /// later proximity elsewhere. `eq` compares routing values.
    pub(crate) fn cancel_window(
        &mut self,
        window: &V,
        eq: impl Fn(&V, &V) -> bool,
    ) -> Vec<(V, PenAction)> {
        let mut actions = Vec::new();
        for tool in self.tools.values_mut() {
            let held = tool.window.as_ref().is_some_and(|w| eq(w, window));
            if !held {
                continue;
            }
            if tool.tip_down || tool.barrel_down {
                if let Some((w, action)) = Self::release_held_tool(tool) {
                    actions.push((w, action));
                }
            }
            tool.window = None;
        }
        actions
    }

    fn tool(&mut self, key: &K) -> &mut PenTool<V> {
        self.tools.entry(key.clone()).or_default()
    }

    fn release_held(&mut self, key: &K) -> Option<(V, PenAction)> {
        let tool = self.tools.get_mut(key)?;
        Self::release_held_tool(tool)
    }

    fn release_held_tool(tool: &mut PenTool<V>) -> Option<(V, PenAction)> {
        let window = tool.window.clone()?;
        let (button, held) = if tool.tip_down {
            (MouseButton::Left, &mut tool.tip_down)
        } else if tool.barrel_down {
            (MouseButton::Right, &mut tool.barrel_down)
        } else {
            return None;
        };
        *held = false;
        Some((
            window,
            PenAction::Up {
                button,
                position: tool.position,
            },
        ))
    }

    fn forget(&mut self, key: &K) -> Vec<(V, PenAction)> {
        let Some(mut tool) = self.tools.remove(key) else {
            return Vec::new();
        };
        Self::release_held_tool(&mut tool).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    type Tracker = PenTracker<u32, u32>;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn hover_and_tip_drag_are_mouse_moves() {
        let mut pens: Tracker = PenTracker::new();
        pens.tool_added(1);
        // No proximity yet: motion has nowhere to go.
        assert_eq!(pens.motion(&1, at(10., 10.)), None);
        pens.proximity_in(&1, 7);
        assert_eq!(
            pens.motion(&1, at(20., 30.)),
            Some((
                7,
                PenAction::Move {
                    position: at(20., 30.),
                    pressed: None
                }
            ))
        );
        assert_eq!(
            pens.tip_down(&1),
            Some((
                7,
                PenAction::Down {
                    button: MouseButton::Left,
                    position: at(20., 30.)
                }
            ))
        );
        // A second tip-down is a repeat, not a new press.
        assert_eq!(pens.tip_down(&1), None);
        assert_eq!(
            pens.motion(&1, at(40., 50.)),
            Some((
                7,
                PenAction::Move {
                    position: at(40., 50.),
                    pressed: Some(MouseButton::Left)
                }
            ))
        );
        assert_eq!(
            pens.tip_up(&1),
            Some((
                7,
                PenAction::Up {
                    button: MouseButton::Left,
                    position: at(40., 50.)
                }
            ))
        );
        assert_eq!(pens.tip_up(&1), None, "a second lift releases nothing");
    }

    #[test]
    fn barrel_buttons_are_the_right_button() {
        let mut pens: Tracker = PenTracker::new();
        pens.proximity_in(&1, 7);
        for code in [331, 332] {
            let _ = pens.motion(&1, at(5., 5.));
            assert_eq!(
                pens.button(&1, code, true),
                Some((
                    7,
                    PenAction::Down {
                        button: MouseButton::Right,
                        position: at(5., 5.)
                    }
                )),
                "evdev {code} presses as right"
            );
            assert_eq!(
                pens.motion(&1, at(6., 6.)),
                Some((
                    7,
                    PenAction::Move {
                        position: at(6., 6.),
                        pressed: Some(MouseButton::Right)
                    }
                ))
            );
            assert_eq!(
                pens.button(&1, code, false),
                Some((
                    7,
                    PenAction::Up {
                        button: MouseButton::Right,
                        position: at(6., 6.)
                    }
                ))
            );
        }
        assert_eq!(
            pens.button(&1, 0x110, true),
            None,
            "BTN_EXTRA is not a barrel button"
        );
    }

    #[test]
    fn an_eraser_tool_is_ignored_entirely() {
        let mut pens: Tracker = PenTracker::new();
        pens.proximity_in(&1, 7);
        let _ = pens.set_type(&1, true);
        assert_eq!(pens.motion(&1, at(1., 1.)), None);
        assert_eq!(pens.tip_down(&1), None);
        assert_eq!(pens.button(&1, 331, true), None);
    }

    #[test]
    fn leaving_or_removal_releases_a_held_tip() {
        let mut pens: Tracker = PenTracker::new();
        pens.proximity_in(&1, 7);
        let _ = pens.motion(&1, at(3., 4.));
        let _ = pens.tip_down(&1);
        assert_eq!(
            pens.proximity_out(&1),
            vec![(
                7,
                PenAction::Up {
                    button: MouseButton::Left,
                    position: at(3., 4.)
                }
            )]
        );
        assert_eq!(pens.motion(&1, at(9., 9.)), None, "the tool is forgotten");
    }

    #[test]
    fn cancelling_a_window_releases_only_its_tools() {
        let mut pens: Tracker = PenTracker::new();
        pens.proximity_in(&1, 7);
        pens.proximity_in(&2, 8);
        let _ = pens.motion(&1, at(1., 1.));
        let _ = pens.motion(&2, at(2., 2.));
        let _ = pens.tip_down(&1);
        let _ = pens.tip_down(&2);
        let released = pens.cancel_window(&7, |a, b| a == b);
        assert_eq!(
            released,
            vec![(
                7,
                PenAction::Up {
                    button: MouseButton::Left,
                    position: at(1., 1.)
                }
            )]
        );
        assert_eq!(
            pens.motion(&1, at(5., 5.)),
            None,
            "window 7's tool lost its routing"
        );
        assert!(
            pens.motion(&2, at(5., 5.)).is_some(),
            "window 8's tool still routes"
        );
    }
}
