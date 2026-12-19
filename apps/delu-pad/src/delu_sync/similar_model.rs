//! The similar-notes model: one copy for every window, loaded on first need and freed again
//! when nothing has used it for [`IDLE_FREE`]. Loading takes a few milliseconds (7 ms from
//! the file cache, about 33 MB of footprint, all of it given back), so freeing is cheap to
//! undo. Callers keep their handle across a free: the next embed reads the files again.
//! The web build never frees: a page's memory does not shrink, and its storage is async.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use delu_embed::Embedder;
use futures::channel::mpsc;
use futures::future::Shared;
use futures::{FutureExt as _, StreamExt as _};
use gpui::{App, Global, Task};

/// How long the model stays in memory with nothing embedding.
pub(crate) const IDLE_FREE: Duration = Duration::from_secs(10 * 60);

/// Reads the model's files; the error is the line to show.
pub(crate) type Load = Arc<dyn Fn() -> Result<Arc<dyn Embedder>, String> + Send + Sync>;

/// What a load comes to, shared by every window that asked while it ran.
pub(crate) type Loading = Shared<Task<Result<Arc<Resident>, String>>>;

struct State {
    model: Option<Arc<dyn Embedder>>,
    /// Switched off: nothing is read again through this handle.
    closed: bool,
}

/// The handle the Graph and the reader hold.
pub(crate) struct Resident {
    state: Mutex<State>,
    /// `None`: stays in memory.
    reload: Option<Load>,
    dim: usize,
    uses: AtomicU64,
    reloaded: mpsc::UnboundedSender<()>,
    /// Taken by the idle watch.
    watch: Mutex<Option<mpsc::UnboundedReceiver<()>>>,
}

impl Resident {
    pub(crate) fn new(model: Arc<dyn Embedder>, reload: Option<Load>) -> Arc<Self> {
        let (reloaded, watch) = mpsc::unbounded();
        Arc::new(Self {
            dim: model.dim(),
            state: Mutex::new(State {
                model: Some(model),
                closed: false,
            }),
            reload,
            uses: AtomicU64::new(0),
            reloaded,
            watch: Mutex::new(Some(watch)),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the model is in memory now.
    pub(crate) fn in_memory(&self) -> bool {
        self.state().model.is_some()
    }

    /// The model, read again if it was freed.
    fn model(&self) -> Option<Arc<dyn Embedder>> {
        self.uses.fetch_add(1, Ordering::Relaxed);
        let mut state = self.state();
        if state.model.is_none() && !state.closed {
            state.model = self.reload.as_ref().and_then(|load| load().ok());
            if state.model.is_some() {
                let _ = self.reloaded.unbounded_send(());
            }
        }
        state.model.clone()
    }

    /// Reads the model back before it is asked for.
    pub(crate) fn warm(&self) {
        let _ = self.model();
    }

    /// Lets the memory go until the next use.
    fn free(&self) {
        if self.reload.is_some() {
            self.state().model = None;
        }
    }

    fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.model = None;
    }
}

impl Embedder for Resident {
    fn dim(&self) -> usize {
        self.dim
    }

    fn embed(&self, text: &str) -> Vec<f32> {
        self.model().map_or_else(Vec::new, |m| m.embed(text))
    }

    fn embed_into(&self, text: &str, out: &mut Vec<f32>) {
        match self.model() {
            Some(m) => m.embed_into(text, out),
            None => out.clear(),
        }
    }

    /// Asked often, so it never reads the files.
    fn available(&self) -> bool {
        !self.state().closed
    }
}

#[derive(Default)]
struct Home {
    ready: Option<Arc<Resident>>,
    loading: Option<Loading>,
}

impl Global for Home {}

/// The copy already loaded, if there is one.
pub(crate) fn ready(cx: &App) -> Option<Arc<Resident>> {
    cx.try_global::<Home>().and_then(|h| h.ready.clone())
}

/// Loads the one copy, or joins the load already running.
pub(crate) fn load(cx: &mut App, load: Load) -> Loading {
    if let Some(m) = ready(cx) {
        return Task::ready(Ok(m)).shared();
    }
    if let Some(running) = cx.try_global::<Home>().and_then(|h| h.loading.clone()) {
        return running;
    }
    let task = cx.background_executor().spawn(async move {
        let model = load()?;
        let again = (!cfg!(target_family = "wasm")).then_some(load);
        Ok(Resident::new(model, again))
    });
    let shared = task.shared();
    cx.default_global::<Home>().loading = Some(shared.clone());
    shared
}

/// Keeps `model` as the copy every window uses, and watches it for idleness.
pub(crate) fn keep(cx: &mut App, model: &Arc<Resident>) {
    let home = cx.default_global::<Home>();
    home.loading = None;
    if home.ready.as_ref().is_some_and(|m| Arc::ptr_eq(m, model)) {
        return;
    }
    home.ready = Some(model.clone());
    let watch = model
        .watch
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(reloaded) = watch
        && model.reload.is_some()
    {
        free_when_idle(cx, Arc::downgrade(model), reloaded);
    }
}

/// A load failed: the next need tries again.
pub(crate) fn load_failed(cx: &mut App) {
    cx.default_global::<Home>().loading = None;
}

/// Similar notes were switched off: every holder's copy goes now.
pub(crate) fn release(cx: &mut App) {
    if !cx.has_global::<Home>() {
        return;
    }
    let home = cx.global_mut::<Home>();
    home.loading = None;
    if let Some(m) = home.ready.take() {
        m.close();
    }
}

/// One timer while the model is in memory, none while it is not.
fn free_when_idle(cx: &mut App, model: Weak<Resident>, mut reloaded: mpsc::UnboundedReceiver<()>) {
    cx.spawn(async move |cx| {
        loop {
            loop {
                let Some(before) = model.upgrade().map(|m| m.uses.load(Ordering::Relaxed)) else {
                    return;
                };
                cx.background_executor().timer(IDLE_FREE).await;
                let Some(m) = model.upgrade() else { return };
                if m.uses.load(Ordering::Relaxed) == before {
                    m.free();
                    break;
                }
            }
            if reloaded.next().await.is_none() {
                return;
            }
        }
    })
    .detach();
}

#[cfg(test)]
thread_local! {
    static TEST_LOAD: std::cell::RefCell<Option<Load>> = const { std::cell::RefCell::new(None) };
}

/// Tests never read this machine's files: they hand in what a load returns.
#[cfg(test)]
pub(crate) fn set_load_for_test(load: Option<Load>) {
    TEST_LOAD.with(|l| *l.borrow_mut() = load);
}

/// How this build reads the model from `dir`; `None` in a test that handed nothing in.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn from_folder(dir: std::path::PathBuf) -> Option<Load> {
    #[cfg(test)]
    {
        let _ = dir;
        TEST_LOAD.with(|l| l.borrow().clone())
    }
    #[cfg(not(test))]
    {
        Some(Arc::new(move || super::embed::load_model(&dir)))
    }
}
