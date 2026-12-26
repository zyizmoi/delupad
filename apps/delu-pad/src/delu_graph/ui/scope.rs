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
    /// The notes carrying one tag (without the `#`).
    Tag(String),
    /// The notes edited in the last `days` local days.
    EditedWithin { days: u32 },
}

impl Scope {
    /// The scope button's label.
    pub(crate) fn label(&self) -> String {
        match self {
            Scope::All => "All notes".to_owned(),
            Scope::Folder(f) => f.clone(),
            Scope::Near => "Near this note".to_owned(),
            Scope::Tag(t) => format!("#{t}"),
            Scope::EditedWithin { days } => format!("Edited in the last {days} days"),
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
    /// The set last made: (scene id, scope, open note, today) it was made for, its number, the notes in it.
    cache: RefCell<Option<(u64, Scope, Option<String>, u32, u64, Rc<HashSet<u32>>)>>,
    count: Cell<u64>,
}

/// The first path segment of a note that sits in a folder. A note of another main folder is in
/// none of this one's.
pub(super) fn top_of(path: &str) -> Option<&str> {
    if delu_graph::NoteKey::outside_parts(path).is_some() {
        return None;
    }
    path.split_once('/').map(|(t, _)| t)
}

impl ScopeUi {
    /// The notes in scope (a number that changes with the set, and the set), or none for all of them.
    /// The notes in scope (a number that changes with the set, and the set), or none for all of them.
    /// `today` is the local day (days since the epoch): the pure code reads no clock.
    pub(crate) fn set(
        &self,
        scene: &Scene,
        open: Option<&str>,
        mask: u16,
        today: u32,
    ) -> Option<(u64, Rc<HashSet<u32>>)> {
        if self.scope == Scope::All {
            return None;
        }
        let sid = scene.id;
        let open = open.map(str::to_owned);
        if let Some((s, sc, o, day, n, set)) = &*self.cache.borrow()
            && *s == sid
            && *sc == self.scope
            && *o == open
            && *day == today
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
            Scope::Tag(t) => scene
                .tag_notes
                .get(t)
                .map(|notes| notes.iter().copied().collect())
                .unwrap_or_default(),
            Scope::EditedWithin { days } => {
                let since = today.saturating_sub(*days);
                scene
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.edited.is_some_and(|d| d >= since))
                    .map(|(i, _)| i as u32)
                    .collect()
            }
        };
        let n = self.count.get() + 1;
        self.count.set(n);
        let set = Rc::new(set);
        *self.cache.borrow_mut() = Some((sid, self.scope.clone(), open, today, n, set.clone()));
        Some((n, set))
    }
}

impl Workspace {
    /// The notes a narrowed scope keeps and the number that changes with them, from the scene
    /// (the loose list follows the same scope as the canvas, QA 51 F3).
    pub(crate) fn gx_scope_notes(&self, scene: &Scene) -> Option<(u64, Rc<HashSet<u32>>)> {
        self.gx
            .scope
            .set(scene, self.reader.path.as_deref(), self.gx.mask, today())
    }
}

/// The local day, days since the Unix epoch: what "Edited in the last 30 days" counts from.
pub(crate) fn today() -> u32 {
    let secs = crate::delu_reader::clock::now_ms() / 1000;
    let off = crate::time::local_offset();
    ((secs as i64 + off).div_euclid(86_400)).clamp(0, u32::MAX as i64) as u32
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
            .set(s, self.reader.path.as_deref(), self.gx.mask, today())?;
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
        let today = today();
        let edited = Scope::EditedWithin { days: 30 };
        let last30 = scene.as_deref().map_or(0, |s| {
            let since = today.saturating_sub(30);
            s.nodes
                .iter()
                .filter(|n| n.edited.is_some_and(|d| d >= since))
                .count()
        });
        let mut tags: Vec<(&str, usize)> = scene
            .as_deref()
            .map(|s| {
                s.tag_notes
                    .iter()
                    .map(|(t, n)| (t.as_str(), n.len()))
                    .collect()
            })
            .unwrap_or_default();
        tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        tags.truncate(12);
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
            // room for "Edited in the last 30 days" beside its count and tick
            .w(px(menu_w::scaled(menu_w::MD)))
            .dismiss(&[Some(b)], crate::docmenu::on_ws(cx, close))
            .keyboard(crate::docmenu::on_ws(cx, close))
            .child(
                MenuItem::new("gx-scope-all")
                    .label("All notes")
                    .trailing(all.to_string())
                    .checked(now == Scope::All)
                    .on_click(pick(Scope::All)),
            )
            .child(
                MenuItem::new("gx-scope-near")
                    .label("Near this note")
                    .when_some(self.gx_near_count(), |m, n| m.trailing(n.to_string()))
                    .checked(now == Scope::Near)
                    .disabled(!near)
                    .on_click(pick(Scope::Near)),
            )
            .child(
                MenuItem::new("gx-scope-edited")
                    .label("Edited in the last 30 days")
                    .trailing(last30.to_string())
                    .checked(now == edited)
                    .on_click(pick(edited)),
            );
        if !tags.is_empty() {
            menu = menu
                .child(MenuSeparator::new())
                .child(MenuLabel::new("Tags"));
            for (i, (t, n)) in tags.into_iter().enumerate() {
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("gx-scope-tag-{i}")))
                        .label(format!("#{t}"))
                        .trailing(n.to_string())
                        .checked(now == Scope::Tag(t.to_owned()))
                        .on_click(pick(Scope::Tag(t.to_owned()))),
                );
            }
        }
        if !folders.is_empty() {
            menu = menu
                .child(MenuSeparator::new())
                .child(MenuLabel::new("Folders"));
            for (i, (f, n)) in folders.into_iter().enumerate() {
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("gx-scope-{i}")))
                        .label(f.to_owned())
                        .trailing(n.to_string())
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
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_graph::NoteKey;

    fn note(edited: Option<u32>) -> super::super::scene::SNode {
        super::super::scene::SNode {
            key: NoteKey::new("a.md").unwrap(),
            title: "A".into(),
            p: [0., 0.],
            deg: 0,
            area: None,
            loose: false,
            edited,
            ideas: Vec::new(),
        }
    }

    #[test]
    fn labels_name_the_tag_and_the_window() {
        assert_eq!(Scope::Tag("cities".into()).label(), "#cities");
        assert_eq!(
            Scope::EditedWithin { days: 30 }.label(),
            "Edited in the last 30 days"
        );
    }

    /// The 30-day set includes its boundary day and never a note with no edit date.
    #[test]
    fn edited_within_keeps_the_boundary_and_skips_unknowns() {
        let mut scene = Scene::default();
        for (i, day) in [Some(70u32), Some(100), Some(69), None]
            .into_iter()
            .enumerate()
        {
            let mut n = note(day);
            n.key = NoteKey::new(format!("n{i}.md")).unwrap();
            scene.nodes.push(n);
        }
        let scene = Rc::new(scene);
        let ui = ScopeUi {
            scope: Scope::EditedWithin { days: 30 },
            ..Default::default()
        };
        let (_, set) = ui
            .set(&scene, None, super::super::scene::ALL_ON, 100)
            .unwrap();
        assert_eq!(*set, HashSet::from([0, 1]));
    }

    /// A tag set comes from the scene, deduped; the cache returns the same Rc
    /// for the same inputs and a new one for another scene.
    #[test]
    fn a_tag_scope_reads_the_scene_and_caches_it() {
        let mut scene = Scene::default();
        scene.id = 1;
        for i in 0..3 {
            let mut n = note(None);
            n.key = NoteKey::new(format!("n{i}.md")).unwrap();
            scene.nodes.push(n);
            scene.by_path.insert(format!("n{i}.md"), i as u32);
        }
        scene.tag_notes.insert("cities".into(), vec![0, 2]);
        let scene = Rc::new(scene);
        let ui = ScopeUi {
            scope: Scope::Tag("cities".into()),
            ..Default::default()
        };
        let (n, set) = ui
            .set(&scene, None, super::super::scene::ALL_ON, 1)
            .unwrap();
        assert_eq!(*set, HashSet::from([0, 2]));
        let (n2, set2) = ui
            .set(&scene, None, super::super::scene::ALL_ON, 1)
            .unwrap();
        assert_eq!(n, n2);
        assert!(Rc::ptr_eq(&set, &set2), "the cache hands back the same set");
        let mut other = Scene::default();
        other.id = 2;
        let other = Rc::new(other);
        let (n3, _) = ui
            .set(&other, None, super::super::scene::ALL_ON, 1)
            .unwrap();
        assert_ne!(n3, n, "another scene makes a new set");
    }
}
