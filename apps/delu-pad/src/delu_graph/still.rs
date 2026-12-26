//! Whether the app is at rest, for work in the background that nobody waits for (CONSTITUTION
//! article 2): it goes on in small steps between what the person does, and stops while the app is
//! not in front on a phone. Nothing polls: a step that has to wait sleeps until the rest would be
//! over, or until the app is in front again.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::channel::oneshot;
use gpui::{
    App, AppLifecyclePhase, AsyncApp, Global, IntoElement, MouseDownEvent, ScrollEvent,
    Styled as _, WeakEntity, canvas,
};

use crate::app::Workspace;
use crate::clock::Instant;

/// No key, press, scroll or edit for this long: the app is at rest.
pub(crate) const REST: Duration = Duration::from_millis(600);

#[derive(Default)]
struct Still {
    touched: Option<Instant>,
    /// Another app is in front (Android and iOS say so).
    away: bool,
    waiting: Vec<oneshot::Sender<()>>,
    /// The libraries whose index was asked for since the app started.
    asked: HashSet<PathBuf>,
}

impl Global for Still {}

/// Hears every key, and the app leaving the front and coming back. Call once at start-up.
pub(crate) fn init(cx: &mut App) {
    cx.intercept_keystrokes(|_, _, cx| touched(cx)).detach();
    cx.on_app_lifecycle(|phase, cx| match phase {
        AppLifecyclePhase::Background => set_away(true, cx),
        AppLifecyclePhase::Foreground | AppLifecyclePhase::Active => set_away(false, cx),
        _ => {}
    })
    .detach();
}

pub(crate) fn set_away(away: bool, cx: &mut App) {
    cx.default_global::<Still>().away = away;
    if !away {
        wake(cx);
    }
}

/// Hears every press and scroll in the window it is drawn in, whatever takes it. It has no size.
/// A tap and a touch scroll arrive as these too, so sync looks for changes from here as well.
pub(crate) fn ear(workspace: WeakEntity<Workspace>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let ws = workspace.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    touched(cx);
                    let _ = ws.update(cx, |w, cx| w.dsync_look(cx));
                }
            });
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                if phase.capture() {
                    touched(cx);
                    let _ = workspace.update(cx, |w, cx| w.dsync_look(cx));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The person did something.
pub(crate) fn touched(cx: &mut App) {
    cx.default_global::<Still>().touched = Some(crate::clock::now());
}

/// Whether the index of the library at `root` was not asked for since the app started; it is now.
pub(crate) fn first(root: &Path, cx: &mut App) -> bool {
    cx.default_global::<Still>().asked.insert(root.to_owned())
}

/// Somebody waits for the work now: what sleeps asks again.
pub(crate) fn wake(cx: &mut App) {
    for tx in std::mem::take(&mut cx.default_global::<Still>().waiting) {
        let _ = tx.send(());
    }
}

/// Comes back when the app is at rest, or at once when `wanted` says that somebody waits.
pub(crate) async fn rest(cx: &AsyncApp, wanted: impl Fn(&App) -> bool) {
    loop {
        let (tx, woken) = oneshot::channel();
        let left = cx.update(|cx| {
            let wanted = wanted(cx);
            let s = cx.default_global::<Still>();
            let left = s.touched.filter(|_| !wanted).map_or(Duration::ZERO, |t| {
                REST.saturating_sub(crate::clock::since(t))
            });
            if s.away || !left.is_zero() {
                s.waiting.retain(|w| !w.is_canceled());
                s.waiting.push(tx);
            }
            (!s.away).then_some(left)
        });
        match left {
            Some(Duration::ZERO) => return,
            Some(left) => {
                let over = Box::pin(cx.background_executor().timer(left));
                futures::future::select(over, woken).await;
            }
            None => {
                let _ = woken.await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn waits(cx: &mut gpui::TestAppContext, wanted: &Rc<Cell<bool>>) -> Rc<Cell<bool>> {
        let done = Rc::new(Cell::new(false));
        let (out, wanted) = (done.clone(), wanted.clone());
        cx.update(|cx| {
            cx.spawn(async move |cx| {
                rest(cx, |_| wanted.get()).await;
                out.set(true);
            })
            .detach();
        });
        cx.run_until_parked();
        done
    }

    /// Work nobody waits for stands still while the person does something, and while another app
    /// is in front.
    #[gpui::test]
    fn the_work_goes_on_at_rest_only(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let wanted = Rc::new(Cell::new(false));
        assert!(waits(cx, &wanted).get(), "nothing was touched yet");
        cx.update(touched);
        let done = waits(cx, &wanted);
        crate::clock::advance(REST / 2);
        cx.update(touched);
        crate::clock::advance(REST / 2);
        cx.run_until_parked();
        assert!(!done.get(), "touched again meanwhile");
        crate::clock::advance(REST);
        cx.run_until_parked();
        assert!(done.get());

        cx.update(|cx| set_away(true, cx));
        wanted.set(true);
        let done = waits(cx, &wanted);
        crate::clock::advance(REST * 10);
        cx.run_until_parked();
        assert!(!done.get(), "not in front");
        cx.update(|cx| set_away(false, cx));
        cx.run_until_parked();
        assert!(done.get());
    }

    /// Somebody who waits for it does not wait for the rest.
    #[gpui::test]
    fn work_that_is_waited_for_goes_on_at_once(cx: &mut gpui::TestAppContext) {
        crate::test_state::fresh(cx);
        let wanted = Rc::new(Cell::new(false));
        cx.update(touched);
        let done = waits(cx, &wanted);
        assert!(!done.get());
        wanted.set(true);
        cx.update(wake);
        cx.run_until_parked();
        assert!(done.get());
    }
}
