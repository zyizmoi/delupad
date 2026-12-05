//! The Graph's scope button ("All notes ▾"): which notes the canvas keeps in full ink. The rest dim in place, as
//! they do round a focused note (spec 6.8, "Filters by scope: a folder"; 6.9), so nothing moves when the scope does.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, IntoElement as _, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, anchored, deferred, prelude::FluentBuilder as _,
    px,
};

use super::scene::Scene;
use crate::app::{View, Workspace};

/// Which notes the Graph shows in full ink.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Every note.
    #[default]
    All,
    /// The notes under one top-level folder of the library.
    Folder(String),
    /// The open note and the notes one step from it.
    Near,
}

impl Scope {
    /// The scope button's label.
    pub(crate) fn label(&self) -> String {
        match self {
            Scope::All => "All notes".to_owned(),
            Scope::Folder(f) => f.clone(),
            Scope::Near => "Near this note".to_owned(),
        }
    }
}

/// The scope's state in the Graph's UI.
#[derive(Default)]
pub(crate) struct ScopeUi {
    pub(crate) scope: Scope,
    /// The menu is open, and where its button is.
    pub(crate) open: bool,
    pub(crate) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The set last made: (scene, scope, open note) it was made for, its number, the notes in it.
    cache: RefCell<Option<(usize, Scope, Option<String>, u64, Rc<HashSet<u32>>)>>,
    count: Cell<u64>,
}

/// The first path segment of a note that sits in a folder.
fn top_of(path: &str) -> Option<&str> {
    path.split_once('/').map(|(t, _)| t)
}

impl ScopeUi {
    /// The notes in scope (a number that changes with the set, and the set), or none for all of them.
    pub(crate) fn set(
        &self,
        scene: &Rc<Scene>,
        open: Option<&str>,
        mask: u16,
    ) -> Option<(u64, Rc<HashSet<u32>>)> {
        if self.scope == Scope::All {
            return None;
        }
        let sid = Rc::as_ptr(scene) as usize;
        let open = open.map(str::to_owned);
        if let Some((s, sc, o, n, set)) = &*self.cache.borrow()
            && *s == sid
            && *sc == self.scope
            && *o == open
        {
            return Some((*n, set.clone()));
        }
        let set: HashSet<u32> = match &self.scope {
            Scope::All => return None,
            Scope::Folder(f) => scene
                .by_path
                .iter()
                .filter(|(p, _)| top_of(p) == Some(f.as_str()))
                .map(|(_, ix)| *ix)
                .collect(),
            Scope::Near => {
                let ix = open.as_deref().and_then(|p| scene.by_path.get(p))?;
                scene.neighbourhood(*ix, 1, mask)
            }
        };
        let n = self.count.get() + 1;
        self.count.set(n);
        let set = Rc::new(set);
        *self.cache.borrow_mut() = Some((sid, self.scope.clone(), open, n, set.clone()));
        Some((n, set))
    }
}

impl Workspace {
    /// How many notes "Near this note" would keep: the open note and its neighbours.
    pub(crate) fn gx_near_count(&self) -> Option<usize> {
        let s = self.gx.scene.as_ref()?;
        let ix = s.by_path.get(self.reader.path.as_deref()?)?;
        Some(s.neighbourhood(*ix, 1, self.gx.mask).len())
    }

    /// What the status strip says of a narrowed scope: "scope: Snailbox · 6 notes".
    pub(crate) fn gx_scope_line(&self) -> Option<String> {
        let s = self.gx.scene.as_ref()?;
        let (_, set) = self
            .gx
            .scope
            .set(s, self.reader.path.as_deref(), self.gx.mask)?;
        Some(format!(
            "scope: {} \u{b7} {}",
            self.gx.scope.scope.label(),
            crate::plural::counted(set.len(), "note")
        ))
    }

    /// The scope menu under the top bar's "All notes ▾": all notes, a folder, or this note's neighbourhood.
    pub(crate) fn gx_scope_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::design::{MenuItem, MenuLabel, MenuSeparator, Popover, menu_w};
        let (true, View::Graph, Some(b)) =
            (self.gx.scope.open, self.view, self.gx.scope.bounds.get())
        else {
            return None;
        };
        let close = |w: &mut Self, cx: &mut Context<Self>| {
            w.gx.scope.open = false;
            cx.notify();
        };
        let now = self.gx.scope.scope.clone();
        let scene = self.gx.scene.clone();
        let near = scene.as_deref().is_some_and(|s| {
            self.reader
                .path
                .as_deref()
                .is_some_and(|p| s.by_path.contains_key(p))
        });
        // the notes in each folder, counted when the menu is drawn (a menu open is rare, and the count is one pass)
        let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
        for t in scene
            .iter()
            .flat_map(|s| s.by_path.keys().filter_map(|p| top_of(p)))
        {
            *folders.entry(t).or_default() += 1;
        }
        let all = scene.as_deref().map_or(0, |s| s.by_path.len());
        let pick = |scope: Scope| {
            cx.listener(move |w, _, _, cx| {
                w.gx.scope.scope = scope.clone();
                w.gx.scope.open = false;
                // The canvas draws from an input it reads when it renders: notify it as well as the
                // Workspace, so the frame with the new scope is drawn even if the menu's close and
                // the workspace's render fall in another order (QA 48 C17: a canvas left on the
                // whole library while the strip already said "scope: Snailbox · 6 notes").
                if let Some(canvas) = w.gx.canvas.clone() {
                    canvas.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            })
        };
        let mut menu = Popover::new("gx-scope-menu")
            .menu()
            .w(px(menu_w::SM))
            .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
            .keyboard(crate::docmenu::on_ws(cx, close))
            .child(
                MenuItem::new("gx-scope-all")
                    .label("All notes")
                    .shortcut(all.to_string())
                    .checked(now == Scope::All)
                    .on_click(pick(Scope::All)),
            )
            .child(
                MenuItem::new("gx-scope-near")
                    .label("Near this note")
                    .when_some(self.gx_near_count(), |m, n| m.shortcut(n.to_string()))
                    .checked(now == Scope::Near)
                    .disabled(!near)
                    .on_click(pick(Scope::Near)),
            );
        if !folders.is_empty() {
            menu = menu
                .child(MenuSeparator::new())
                .child(MenuLabel::new("Folders"));
            for (i, (f, n)) in folders.into_iter().enumerate() {
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("gx-scope-{i}")))
                        .label(f.to_owned())
                        .shortcut(n.to_string())
                        .checked(now == Scope::Folder(f.to_owned()))
                        .on_click(pick(Scope::Folder(f.to_owned()))),
                );
            }
        }
        let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
        Some(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
