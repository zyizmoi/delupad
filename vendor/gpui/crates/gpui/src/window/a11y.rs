//! Accessibility support, provided by [AccessKit][accesskit].
//!
//! For a guide to making your app accessible, see the
//! [Accessibility chapter](https://gpui.rs/docs/app/accessibility/) of the GPUI
//! documentation.
//!
//! ## Architecture
//!
//! ```text
//!                              ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           ┌─▶│ AccessKit Adapter (MacOS)      │◀─▶│ MacOS System APIs   │
//!                           │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//! ┌──────┐   ┌───────────┐  │  ┌────────────────────────────────┐   ┌─────────────────────┐
//! │ GPUI │◀─▶│ AccessKit │◀─┼─▶│ AccessKit Adapter (Windows)    │◀─▶│ Windows System APIs │
//! └──────┘   └───────────┘  │  └────────────────────────────────┘   └─────────────────────┘
//!                           │
//!                           │  ┌────────────────────────────────┐   ┌─────────────────────┐
//!                           └─▶│ AccessKit Adapter (Linux)      │◀─▶│ dbus                │
//!                              └────────────────────────────────┘   └─────────────────────┘
//! ```
//!
//! In order for GPUI apps to be usable for people using assistive technology,
//! we must do a few things:
//! - Inform the system when the UI changes meaningfully. This includes:
//!   - Reporting new/removed/changed UI elements
//!   - *Not* reporting irrelevant UI changes, e.g. an invisible `div()` being
//!     added.
//!   - Reporting the appearance and capabilities of each UI element. For example:
//!     - What does this piece of text say?
//!     - How far along is this progress bar?
//!     - Can this node be focused?
//!     - Can this node have a value directly assigned? (e.g. a slider)
//! - Allowing the system to interact with the UI by dispatching actions to
//!   nodes. Note that AccessKit has its own [`Action`] type, which is not the
//!   [`crate::Action`] trait.
//! - Activate and deactivate accessibility features when requested by the
//!   system.
//!
//! Activating and deactivating at the right time is trivial, so I won't go into
//! detail here. The other two are almost orthogonal in implementation.
//!
//! The state for both lives in the [`A11y`] struct in this module.
//!
//! ### Reporting UI changes
//!
//! Every frame, we build a [`TreeUpdate`] and send it to the platform-specific
//! adapter. A [`TreeUpdate`] is a representation of a subset of the UI tree.
//! When the adapter receives the update, it diffs it against the previous
//! update, and calls platform-specific APIs to inform screen readers about the
//! changes. Nodes may have been created, destroyed, or updated.
//!
//! Each node has an ID, and this ID *should* be stable across frames. If a
//! node's ID changes, then, from AccessKit's point of view, it is a different
//! node.
//!
//! We derive the node ID from the [`GlobalElementId`] in
//! [`GlobalElementId::accesskit_node_id`]. Nodes without [`GlobalElementId`]s
//! cannot produce an AccessKit [`NodeId`], and so are not included in the
//! accessibility tree. We try to warn when using accessibility APIs on
//! [`div()`] without setting an ID.
//!
//! This all happens in [`Drawable::prepaint`]. The [`A11y`] struct maintains a
//! stack of nodes during prepainting, which we can use to calculate the
//! [`NodeId`]s, and record parent-child relationships. Once all [`Element`]s in
//! a frame have been prepainted, we send the resulting [`TreeUpdate`] object to
//! the adapter and the screen reader can announce the changes.
//!
//! #### Synthetic children
//!
//! Additionally, some nodes can register "synthetic children" using
//! [`Element::a11y_synthetic_children`]. Normally, one accesskit node is pushed
//! for every [`Element`] with a role and id. However, sometimes a single
//! element may want to produce many accesskit nodes. These extra nodes are
//! referred to as "synthetic children" of the element providing a non-default
//! [`Element::a11y_synthetic_children`] implementation.
//!
//! The user is provided a builder-style API using [`A11ySubtreeBuilder`], which
//! allows them to create push nodes that are children of the current node, as
//! well as modify the current node itself.
//!
//! GPUI calls this callback *after* prepainting (and just before popping the
//! corresponding element), since this step may need prepaint information to be
//! available. In the future, we may want to add prepaint information more
//! generally to [`Element::write_a11y_info`], but for now that's not necessary.
//!
//! ### Responding to actions
//!
//! On adapter creation, we provide a callback to the adapter, which can be used
//! to dispatch actions. This callback forwards to [`A11y::action_listeners`], a
//! mapping from [`NodeId`]s to action handlers (basically just `Box<dyn
//! Fn()>`).
//!
//! This is populated in:
//! - [`Window::on_a11y_action`], which is called by:
//! - [`Interactivity::paint`], which is called by:
//! - [`StatefulInteractiveElement::on_a11y_action`], which is a public-facing API
//!
//! These are cleared at the start of a frame, and re-populated during painting.
//!
//! [`NodeId`]: accesskit::NodeId

use crate::*;

pub(crate) mod debug;

use crate::{
    App, Bounds, FocusId, Hitbox, HitboxBehavior, HitboxId, Pixels, Point, SharedString, Window,
};
use accesskit::{Action, NodeId, Role, Toggled, TreeUpdate};
use gpui_util::collections::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The fixed AccessKit node ID used for the root of every window's a11y tree.
pub(crate) const ROOT_NODE_ID: NodeId = NodeId(0);

/// A listener for an accessibility action on a specific node.
pub(crate) type A11yActionListener =
    Box<dyn FnMut(Option<&accesskit::ActionData>, &mut Window, &mut App) + 'static>;

/// Per-window accessibility state.
///
/// Manages the AccessKit tree that is built each frame and the mappings
/// needed to dispatch incoming action requests back to the right elements.
pub(crate) struct A11y {
    /// Whether accessibility has been [forcibly disabled] for this window.
    ///
    /// [forcibly disabled]: crate::Application::new_inaccessible
    force_disabled: bool,
    /// Whether a11y features have been requested by the system.
    ///
    /// Updated by AccessKit using callbacks provided to the adapter. Can change
    /// halfway through a frame.
    active_flag: Arc<AtomicBool>,
    /// delu: a11y-changed-nodes — the adapter does not hold the last tree (it has just been
    /// activated, or a tree was built and not handed over), so the next one goes whole. Set by
    /// the activation callback.
    fresh_flag: Arc<AtomicBool>,
    /// delu: a11y-changed-nodes — for tests: every update handed to the platform, oldest first.
    #[cfg(any(test, feature = "test-support"))]
    handed: Vec<TreeUpdate>,
    /// Whether a11y features are active for *this specific frame*.
    ///
    /// At the start of each frame, we load [`Self::active_flag`] (using
    /// [`Self::sync_active_flag`]) and use this to determine whether we
    /// should construct a [`TreeUpdate`] for this frame. It's important that
    /// this value is stable within a frame, because the builder API exposed by
    /// this type maintains a stack of nodes and each must be pushed and popped
    /// exactly once.
    ///
    /// At the end of the frame, we re-call [`Self::sync_active_flag`] to
    /// determine whether we should actually send the finished [`TreeUpdate`].
    active_this_frame: bool,
    pub(crate) nodes: A11yNodeBuilder,
    pub(crate) focus_ids: FxHashMap<NodeId, FocusId>,
    pub(crate) node_bounds: FxHashMap<NodeId, Bounds<Pixels>>,
    /// delu: a11y-menu-names — the name of the control pressed last, and what each menu on
    /// screen was called when it opened.
    pressed: Option<SharedString>,
    menu_names: FxHashMap<NodeId, Option<SharedString>>,
    pub(crate) action_listeners: FxHashMap<NodeId, Vec<(Action, A11yActionListener)>>,
    /// The window's title, used to label the root node so assistive
    /// technology can tell windows apart.
    window_title: Option<SharedString>,
    /// The focus id we most recently reported as having no accessibility node,
    /// used to log at most once per focus change rather than every frame.
    last_focus_without_node: Option<FocusId>,
    /// Retains the last tree update (and, in debug builds, per-node provenance)
    /// so it can be dumped via [`crate::Window::debug_a11y_tree_json`].
    debug: debug::A11yDebug,
    /// Maps a view's [`EntityId`] to its `Render` type name
    #[cfg(debug_assertions)]
    pub(crate) view_type_names: FxHashMap<EntityId, &'static str>,
}

impl A11y {
    pub(crate) fn new(
        active_flag: Arc<AtomicBool>,
        fresh_flag: Arc<AtomicBool>,
        force_disabled: bool,
        window_title: Option<SharedString>,
    ) -> Self {
        Self {
            force_disabled,
            active_flag,
            fresh_flag,
            #[cfg(any(test, feature = "test-support"))]
            handed: Vec::new(),
            active_this_frame: false,
            nodes: A11yNodeBuilder::new(),
            focus_ids: FxHashMap::default(),
            node_bounds: FxHashMap::default(),
            pressed: None,
            menu_names: FxHashMap::default(),
            action_listeners: FxHashMap::default(),
            window_title,
            last_focus_without_node: None,
            debug: debug::A11yDebug::default(),
            #[cfg(debug_assertions)]
            view_type_names: FxHashMap::default(),
        }
    }

    /// Logs (once per focus change) that the focused element is not exposed to
    /// assistive technology because it has no accessibility node. When this
    /// happens, screen readers fall back to announcing the whole window instead
    /// of the focused element. The fix is to give the element both an
    /// `.id(...)` and a `.role(...)`.
    pub(crate) fn note_focus_without_node(&mut self, focus_id: FocusId, reason: &str) {
        if self.last_focus_without_node != Some(focus_id) {
            self.last_focus_without_node = Some(focus_id);
            log::info!(
                "a11y: focused element ({focus_id:?}) has no accessibility node \
                 ({reason}); assistive technology will announce the whole window \
                 instead. Give it both an `.id(...)` and a `.role(...)` to expose it."
            );
        }
    }

    pub(crate) fn set_window_title(&mut self, title: impl Into<SharedString>) {
        self.window_title = Some(title.into());
    }

    /// Ensures that [`Self::is_active`] returns up to date information.
    ///
    /// See the docs for [`Self::active_flag`] and [`Self::active_this_frame`]
    /// for more commentary.
    pub(crate) fn sync_active_flag(&mut self) {
        self.active_this_frame = self.is_enabled() && self.active_flag.load(Ordering::SeqCst);
    }

    pub(crate) fn is_enabled(&self) -> bool {
        !self.force_disabled
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active_this_frame
    }

    pub(crate) fn set_focusable(&mut self, node_id: NodeId, focus_id: FocusId) {
        self.focus_ids.insert(node_id, focus_id);
    }

    /// Report `node_id` as the currently-focused node, if it is present in the
    /// tree.
    ///
    /// Must only be called once per frame.
    pub(crate) fn set_focus(&mut self, node_id: NodeId) {
        // A focused node must have been registered as focusable this frame.
        if !self.focus_ids.contains_key(&node_id) {
            if cfg!(debug_assertions) {
                panic!("set_focus called for a node that was not registered with set_focusable");
            } else {
                log::warn!(
                    "a11y: set_focus called for a node that was not registered with \
                     set_focusable ({node_id:?})"
                );
            }
        }
        if self.nodes.has_node(node_id) {
            // The focused element is properly exposed; reset the dedup so a
            // later focus on a node-less element logs again.
            self.last_focus_without_node = None;
            // delu: a11y-names — a node made up for a clickable element takes the focus only if
            // it ends up with a name and nothing with a role of its own claims it.
            if self.nodes.provisional.contains(&node_id) {
                self.nodes.provisional_focus.get_or_insert(node_id);
            } else {
                self.nodes.set_focus(node_id);
            }
        } else {
            // The element registered a focus handle and an id, but never got a
            // node because it has no role.
            if let Some(focus_id) = self.focus_ids.get(&node_id).copied() {
                self.note_focus_without_node(focus_id, "it has an id but no role");
            }
        }
    }

    pub(crate) fn set_active_descendant(&mut self, node_id: NodeId) {
        // The active descendant must be a descendant of the focused container,
        // not the focused node itself.
        if self.nodes.node_is_focused(node_id) {
            if cfg!(debug_assertions) {
                panic!("set_active_descendant called on the focused node");
            } else {
                log::warn!("a11y: set_active_descendant called on the focused node ({node_id:?})");
            }
            return;
        }
        if self.nodes.has_node(node_id) && self.nodes.focus_is_ancestor_of_current() {
            self.nodes.set_active_descendant(node_id);
        }
    }

    /// delu: a11y-menu-names — a press at `at`: the smallest control there, as the last frame had
    /// it, is what a menu that opens next is called after. Nodes made up for a document's own
    /// words are no opener.
    pub(crate) fn note_press(&mut self, at: Point<Pixels>) {
        let Some(update) = self.debug.last() else {
            return;
        };
        let area = |bounds: &Bounds<Pixels>| bounds.size.width.0 * bounds.size.height.0;
        self.pressed = update
            .nodes
            .iter()
            .filter(|(id, node)| {
                node.supports_action(Action::Click) && !self.nodes.synthetic.contains(id)
            })
            .filter_map(|(id, node)| {
                let bounds = self.node_bounds.get(id)?;
                bounds.contains(&at).then(|| (area(bounds), node))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .and_then(|(_, node)| node.label())
            .map(|name| SharedString::from(name.to_owned()));
    }

    /// delu: a11y-menu-names — a key went down: a menu it opens is called after the control that
    /// has the focus.
    pub(crate) fn note_key(&mut self) {
        match self.debug.last().map(|update| update.focus) {
            Some(focus) => self.note_control(focus),
            None => self.pressed = None,
        }
    }

    /// delu: a11y-menu-names — the control `id` was used: a screen reader's press, or a key with
    /// the focus on it.
    pub(crate) fn note_control(&mut self, id: NodeId) {
        self.pressed = self.debug.last().and_then(|update| {
            let (_, node) = update
                .nodes
                .iter()
                .find(|(node, data)| *node == id && data.supports_action(Action::Click))?;
            Some(SharedString::from(node.label()?.to_owned()))
        });
    }

    /// Clear per-frame state and push the root node to start a new frame.
    pub(crate) fn begin_frame(&mut self) {
        self.focus_ids.clear();
        self.node_bounds.clear();
        self.action_listeners.clear();
        self.nodes.begin_frame(self.window_title.as_ref());
    }

    /// Finalize the tree and produce a [`TreeUpdate`] for the platform adapter: none unless it
    /// is to be handed over, and then only the nodes that changed since the last one
    /// (delu: a11y-changed-nodes).
    pub(crate) fn end_frame(
        &mut self,
        frame: debug::FrameDebugInfo,
        hitboxes: &[Hitbox],
        send: bool,
    ) -> Option<TreeUpdate> {
        self.nodes
            .name_menus(self.pressed.as_ref(), &mut self.menu_names); // delu: a11y-menu-names
        self.nodes.hide_unreachable(&self.node_bounds, hitboxes); // delu: a11y-names
        let update = self.nodes.finalize();
        let previous = self.debug.capture(
            update,
            self.nodes.focus,
            self.nodes.active_descendant,
            self.window_title.as_ref(),
            frame,
        );
        #[cfg(debug_assertions)]
        self.debug.capture_node_info(&self.nodes.node_info);
        if !send {
            self.fresh_flag.store(true, Ordering::SeqCst);
            return None;
        }
        let previous = previous.filter(|_| !self.fresh_flag.swap(false, Ordering::SeqCst));
        let update = changed_since(previous.as_ref(), self.debug.last()?);
        #[cfg(any(test, feature = "test-support"))]
        self.handed.push(update.clone());
        Some(update)
    }

    /// delu: a11y-changed-nodes — for tests: takes what was handed to the platform since the
    /// last call.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn take_handed_for_test(&mut self) -> Vec<TreeUpdate> {
        std::mem::take(&mut self.handed)
    }

    /// delu: a11y-names — switches the tree on, as a screen reader's first request does.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn activate_for_test(&self) {
        self.active_flag.store(true, Ordering::SeqCst);
        self.fresh_flag.store(true, Ordering::SeqCst);
    }

    /// delu: a11y-names — the last tree sent.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn last_update_for_test(&self) -> Option<TreeUpdate> {
        self.debug.last_update()
    }

    pub(crate) fn debug_tree_json(&self) -> Option<String> {
        self.debug.to_json()
    }
}

/// delu: a11y-changed-nodes — what an adapter holding `sent` needs to hold `now`: the nodes that
/// are new or differ. A node that left is dropped by the adapter, as its old parent no longer
/// lists it. The root always goes: Android gives it the window's size on the way.
fn changed_since(sent: Option<&TreeUpdate>, now: &TreeUpdate) -> TreeUpdate {
    let Some(sent) = sent else {
        return now.clone();
    };
    let old: FxHashMap<NodeId, &accesskit::Node> =
        sent.nodes.iter().map(|(id, node)| (*id, node)).collect();
    TreeUpdate {
        nodes: now
            .nodes
            .iter()
            .filter(|(id, node)| *id == ROOT_NODE_ID || old.get(id) != Some(&node))
            .cloned()
            .collect(),
        tree: now.tree.clone(),
        tree_id: now.tree_id,
        focus: now.focus,
    }
}

/// delu: a11y-names — the roles whose name is the text inside them when none is given.
fn named_by_content(role: Role) -> bool {
    matches!(
        role,
        // A clickable element with no role of its own is pushed as a generic container.
        Role::GenericContainer
            | Role::Button
            | Role::CheckBox
            | Role::Link
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::RadioButton
            | Role::Status
            | Role::Switch
            | Role::Tab
    )
}

/// Builder API for synthetic children. See the docs for
/// [`Element::a11y_synthetic_children`].
pub struct A11ySubtreeBuilder<'a> {
    parent_id: NodeId,
    nodes: &'a mut A11yNodeBuilder,
    /// Provenance of the real element whose `a11y_synthetic_children` is
    /// running.
    #[cfg(debug_assertions)]
    creator: debug::NodeCreator,
}

impl<'a> A11ySubtreeBuilder<'a> {
    pub(crate) fn new(parent_id: NodeId, nodes: &'a mut A11yNodeBuilder) -> Self {
        Self {
            parent_id,
            nodes,
            #[cfg(debug_assertions)]
            creator: debug::NodeCreator::default(),
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn with_creator(mut self, creator: debug::NodeCreator) -> Self {
        self.creator = creator;
        self
    }

    /// Derive a [`NodeId`] for a synthetic child.
    ///
    /// The generated ID is based on the hash of `key`, as well as the parent's
    /// ID. This means that `key`s must be unique within the same
    /// [`Element::a11y_synthetic_children`] call, but may be duplicated across
    /// different calls.
    pub fn synthetic_node_id(&self, key: impl Hash) -> NodeId {
        let mut hasher = std::hash::DefaultHasher::default();
        self.parent_id.0.hash(&mut hasher);
        key.hash(&mut hasher);
        NodeId(hasher.finish())
    }

    /// Append a synthetic leaf node as a child of this element's node.
    ///
    /// Returns `false` if a node with this id is already present in the tree,
    /// in which case the node is discarded.
    pub fn push_child(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        let pushed = self.nodes.push_leaf(id, node);
        if pushed {
            self.record_synthetic(id);
        }
        pushed
    }

    /// delu: a11y-nested-nodes — appends a synthetic node that takes children of its own: the
    /// nodes pushed until [`Self::pop_node`] stand under it.
    ///
    /// Returns `false` if a node with this id is already present in the tree, in which case
    /// nothing was pushed and `pop_node` must not be called.
    pub fn push_node(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        let pushed = self.nodes.push(id, node);
        if pushed {
            self.record_synthetic(id);
        }
        pushed
    }

    /// delu: a11y-nested-nodes — ends the node the last successful [`Self::push_node`] began.
    pub fn pop_node(&mut self) {
        self.nodes.pop();
    }

    fn record_synthetic(&mut self, id: NodeId) {
        self.nodes.synthetic.insert(id);
        #[cfg(debug_assertions)]
        self.nodes.record_node_info(
            id,
            debug::NodeDebugInfo {
                synthetic: true,
                view: self.creator.view,
                element_id: self.creator.element_id.clone(),
                source_location: self.creator.source_location,
            },
        );
    }

    /// A mutable reference to the parent node.
    pub fn parent_node(&mut self) -> &mut accesskit::Node {
        self.nodes
            .current_node_mut()
            .expect("A11ySubtreeBuilder exists only while its element's node is on the stack")
    }
}

pub(crate) struct A11yNodeBuilder {
    ids_stack: SmallVec<[NodeId; 16]>,
    nodes_stack: SmallVec<[accesskit::Node; 16]>,
    /// This is the exact type required by accesskit, so we can't just make it a
    /// `FxHashMap<NodeId, Node>` to remove the need for `seen_ids`
    all_nodes: Vec<(NodeId, accesskit::Node)>,
    seen_ids: FxHashSet<NodeId>,
    /// delu: a11y-names — beside `nodes_stack`: the text drawn inside a node that takes its name
    /// from its content, `None` for one that does not.
    content: SmallVec<[Option<String>; 16]>,
    /// delu: a11y-names — for each popped element: its place in `all_nodes`, how many hitboxes
    /// existed when its subtree was done, and whether its centre was inside its content mask.
    extents: Vec<(usize, usize, bool)>,
    /// delu: a11y-names — nodes made up for clickable elements, and the first that had the focus.
    provisional: FxHashSet<NodeId>,
    provisional_focus: Option<NodeId>,
    /// delu: a11y-names — the row title the nodes being pushed stand under.
    field: Option<SharedString>,
    /// delu: a11y-nested-nodes — no node is made up for a clickable element while this is set.
    bare: bool,
    /// delu: a11y-nested-nodes — the synthetic nodes, which go wherever their element goes.
    synthetic: FxHashSet<NodeId>,
    /// delu: a11y-non-modal — the hitboxes of this frame's layers that are not modal.
    pub(crate) non_modal: FxHashSet<HitboxId>,
    /// delu: a11y-plain-text — how many texts have been drawn at each place this frame.
    texts: FxHashMap<u64, u32>,
    /// The node that GPUI considers focused. Note that this may be different to
    /// what is reported to accesskit - see [`Self::active_descendant`]
    focus: Option<NodeId>,
    /// If a node calls `.aria_active_descendant()`, AND an ancestor is focused,
    /// override it as the focused node. This supports the "active descendant"
    /// pattern, which allows a focused container to act as if a descendant is
    /// focused.
    active_descendant: Option<NodeId>,
    #[cfg(debug_assertions)]
    node_info: FxHashMap<NodeId, debug::NodeDebugInfo>,
}

impl A11yNodeBuilder {
    fn new() -> Self {
        Self {
            ids_stack: SmallVec::new(),
            nodes_stack: SmallVec::new(),
            all_nodes: Vec::new(),
            seen_ids: FxHashSet::default(),
            content: SmallVec::new(),
            extents: Vec::new(),
            provisional: FxHashSet::default(),
            provisional_focus: None,
            field: None,
            bare: false,
            synthetic: FxHashSet::default(),
            non_modal: FxHashSet::default(),
            texts: FxHashMap::default(),
            focus: None,
            active_descendant: None,
            #[cfg(debug_assertions)]
            node_info: FxHashMap::default(),
        }
    }

    /// Records provenance for a node already pushed this frame. Debug builds only.
    #[cfg(debug_assertions)]
    pub(crate) fn record_node_info(&mut self, id: NodeId, info: debug::NodeDebugInfo) {
        self.node_info.insert(id, info);
    }

    #[must_use]
    fn can_push(&mut self, id: NodeId) -> bool {
        debug_assert!(!self.ids_stack.is_empty(), "node pushed before push_root");

        if !self.seen_ids.insert(id) {
            debug_assert!(
                false,
                "Duplicate a11y node id: {id:?}. In a release build, this node would be silently discarded from the a11y tree."
            );
            return false;
        }

        true
    }

    /// Push a new node onto the stack. It becomes a child of the current
    /// top-of-stack node.
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.nodes_stack.last_mut() {
            parent.push_child(id);
        }
        self.ids_stack.push(id);
        self.content
            .push((node.label().is_none() && named_by_content(node.role())).then(String::new));
        self.nodes_stack.push(node);
        true
    }

    /// delu: a11y-names — [`Self::push`] for a node GPUI made up for a clickable element: two
    /// elements with one id were harmless before it had a node, so the second is just left out.
    pub(crate) fn push_provisional(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        let pushed = !self.bare && !self.seen_ids.contains(&id) && self.push(id, node);
        if pushed {
            self.provisional.insert(id);
        }
        pushed
    }

    /// delu: a11y-names — adds drawn text to the name of the nearest node that takes its name from
    /// its content.
    ///
    /// delu: a11y-plain-text — returns whether the text is no control's and no node's, and is to
    /// be told on its own ([`Self::push_text`]).
    #[must_use]
    pub(crate) fn add_text(&mut self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        // A text element's own node, or a label the app made, may say its words already.
        let mut told = false;
        for (node, content) in self.nodes_stack.iter().zip(&mut self.content).rev() {
            // A text element's own node is no name of its own: its parent's is.
            if node.role() == Role::Label {
                told |= node.value().is_some() || node.label().is_some();
                continue;
            }
            if let Some(content) = content {
                if !content.is_empty() {
                    content.push(' ');
                }
                content.push_str(text);
                return false;
            }
            // What draws its own value (a field) or has a name of its own says no more.
            return !told
                && !self.bare
                && matches!(
                    node.role(),
                    Role::Window | Role::Group | Role::Dialog | Role::AlertDialog | Role::Menu
                );
        }
        false
    }

    /// delu: a11y-plain-text — a node for words that are no control's, under the current node.
    /// `path` says where in the element tree they are drawn, which with their place among the
    /// texts drawn there is what keeps the node's id from frame to frame.
    pub(crate) fn push_text(&mut self, path: impl Hash, text: &str) -> Option<NodeId> {
        let parent = *self.ids_stack.last()?;
        let mut hasher = std::hash::DefaultHasher::default();
        ("a11y-text", parent.0).hash(&mut hasher);
        path.hash(&mut hasher);
        let at = self.texts.entry(hasher.finish()).or_insert(0);
        *at += 1;
        at.hash(&mut hasher);
        let id = NodeId(hasher.finish());
        let mut node = accesskit::Node::new(Role::Label);
        node.set_value(text.trim());
        if !self.push_leaf(id, node) {
            return None;
        }
        self.synthetic.insert(id);
        Some(id)
    }

    /// delu: a11y-plain-text — sets the bounds of the node pushed last, and notes it for
    /// [`Self::hide_unreachable`] as [`Self::mark_extent`] does for an element's node.
    pub(crate) fn place_text(&mut self, bounds: accesskit::Rect, hitboxes: usize, on_screen: bool) {
        if let Some((_, node)) = self.all_nodes.last_mut() {
            node.set_bounds(bounds);
            self.extents
                .push((self.all_nodes.len() - 1, hitboxes, on_screen));
        }
    }

    /// delu: a11y-names — sets the row title, and returns the one it replaces.
    pub(crate) fn set_field(&mut self, field: Option<SharedString>) -> Option<SharedString> {
        std::mem::replace(&mut self.field, field)
    }

    /// delu: a11y-nested-nodes — sets whether clickable elements are left without a node, and
    /// returns what it replaces.
    pub(crate) fn set_bare(&mut self, bare: bool) -> bool {
        std::mem::replace(&mut self.bare, bare)
    }

    /// delu: a11y-names — makes the nearest node that can be a control an on/off one.
    pub(crate) fn set_control(&mut self, role: Role, state: Toggled) {
        if let Some(node) = self
            .nodes_stack
            .iter_mut()
            .rev()
            .find(|node| node.role() != Role::Label)
            && named_by_content(node.role())
        {
            node.set_role(role);
            node.set_toggled(state);
        }
    }

    /// delu: a11y-names — gives a named, made-up node the focus nothing else claimed.
    fn resolve_provisional_focus(&mut self) {
        if let Some(id) = self.provisional_focus
            && self.focus.is_none()
            && self
                .all_nodes
                .iter()
                .any(|(node_id, node)| *node_id == id && node.role() != Role::GenericContainer)
        {
            self.focus = Some(id);
        }
    }

    /// delu: a11y-names — notes where the node about to be popped ends.
    pub(crate) fn mark_extent(&mut self, hitboxes: usize, on_screen: bool) {
        self.extents.push((self.all_nodes.len(), hitboxes, on_screen));
    }

    /// delu: a11y-names — takes out of the tree what a finger cannot reach: a node scrolled out of
    /// its content mask, or with a blocking layer (a sheet, a drawer, a menu) painted over its
    /// centre after it. An action is a press at that centre, so it would land on the layer. The
    /// node's children stay and are judged on their own.
    ///
    /// delu: a11y-keys-node — the node that has the keys is not judged by what is painted over its
    /// centre: a field as big as the page has bars over it while it is typed in, and to drop it
    /// would send the screen reader to the window. A sheet that is to hide it takes the keys, and
    /// a modal layer still does.
    ///
    /// delu: a11y-non-modal — a layer that is not modal hides only what a press would reach: a node
    /// with nothing to press (the page's text) is still read behind it.
    fn hide_unreachable(
        &mut self,
        bounds: &FxHashMap<NodeId, Bounds<Pixels>>,
        hitboxes: &[Hitbox],
    ) {
        self.resolve_provisional_focus();
        let mut covered = FxHashSet::default();
        for &(index, end, on_screen) in &self.extents {
            let Some((id, node)) = self.all_nodes.get(index) else {
                continue;
            };
            // delu: a11y-non-modal
            let pressable = node.supports_action(Action::Click);
            let under = !on_screen
                || bounds.get(id).is_some_and(|bounds| {
                    // delu: a11y-keys-node
                    if self.focus == Some(*id) {
                        return false;
                    }
                    let centre = bounds.center();
                    hitboxes.get(end..).unwrap_or_default().iter().any(|above| {
                        above.behavior != HitboxBehavior::Normal
                            // delu: a11y-non-modal
                            && (pressable || !self.non_modal.contains(&above.id))
                            && above
                                .bounds
                                .intersect(&above.content_mask.bounds)
                                .contains(&centre)
                    })
                });
            if under {
                covered.insert(*id);
            }
        }
        // delu: a11y-nested-nodes — what stands under a covered element's synthetic nodes is
        // covered with them: it has no bounds of its own to be judged by.
        for (id, node) in self.all_nodes.iter().rev() {
            if covered.contains(id) {
                covered.extend(
                    node.children()
                        .iter()
                        .copied()
                        .filter(|child| self.synthetic.contains(child)),
                );
            }
        }
        // An open menu is all there is until it shuts. `all_nodes` holds children before their
        // parent, so one pass from the end reaches every descendant.
        let mut modal: FxHashSet<NodeId> = self
            .all_nodes
            .iter()
            .filter(|(id, node)| node.is_modal() && !covered.contains(id))
            .map(|(id, _)| *id)
            .collect();
        if !modal.is_empty() {
            for (id, node) in self.all_nodes.iter().rev() {
                if modal.contains(id) {
                    modal.extend(node.children().iter().copied());
                }
            }
        }
        for (id, node) in &mut self.all_nodes {
            let outside = !modal.is_empty() && !modal.contains(id) && node.role() != Role::Window;
            if outside || covered.contains(id) {
                node.set_role(Role::GenericContainer);
                node.clear_actions();
                node.clear_live();
                if self.focus == Some(*id) {
                    self.focus = None;
                }
            }
        }
    }

    /// delu: a11y-menu-names — names each open menu that has no name of its own: a submenu after
    /// the row that shows it open, any other after `pressed`. A menu keeps the name it opened
    /// with for as long as it is drawn, so `names` holds only this frame's menus afterwards.
    fn name_menus(
        &mut self,
        pressed: Option<&SharedString>,
        names: &mut FxHashMap<NodeId, Option<SharedString>>,
    ) {
        let open_row = self
            .all_nodes
            .iter()
            .find(|(_, node)| {
                matches!(node.role(), Role::MenuItem | Role::MenuItemCheckBox)
                    && node.is_expanded() == Some(true)
            })
            .and_then(|(_, node)| node.label())
            .map(|name| SharedString::from(name.to_owned()));
        let mut shown = FxHashMap::default();
        for (id, node) in &mut self.all_nodes {
            if !(node.role() == Role::Menu || node.is_modal()) || node.label().is_some() {
                continue;
            }
            let name = names
                .get(id)
                .cloned()
                .unwrap_or_else(|| open_row.as_ref().or(pressed).cloned());
            if let Some(name) = &name {
                node.set_label(name.to_string());
            }
            shown.insert(*id, name);
        }
        *names = shown;
    }

    /// Add a leaf node as a child of the current top-of-stack node, without
    /// pushing it onto the stack. Semantically equivalent to a [`Self::push`]
    /// followed by a [`Self::pop`].
    ///
    /// Returns `true` if the node was successfully pushed.
    pub(crate) fn push_leaf(&mut self, id: NodeId, node: accesskit::Node) -> bool {
        if !self.can_push(id) {
            return false;
        }

        if let Some(parent) = self.nodes_stack.last_mut() {
            parent.push_child(id);
        }
        self.all_nodes.push((id, node));
        true
    }

    pub(crate) fn current_node_mut(&mut self) -> Option<&mut accesskit::Node> {
        self.nodes_stack.last_mut()
    }

    /// Pop the current node off the stack and finalize it into the all_nodes
    /// list.
    pub(crate) fn pop(&mut self) {
        debug_assert!(self.ids_stack.len() > 1, "pop would remove the root node");

        if let (Some(id), Some(mut node)) = (self.ids_stack.pop(), self.nodes_stack.pop()) {
            // delu: a11y-names
            if let Some(Some(text)) = self.content.pop() {
                match &self.field {
                    Some(field) if text.is_empty() => node.set_label(field.to_string()),
                    Some(field) => node.set_label(format!("{field}, {text}")),
                    None if !text.is_empty() => node.set_label(text),
                    None => {}
                }
            }
            if node.role() == Role::GenericContainer && node.label().is_some() {
                node.set_role(Role::Button);
            }
            self.all_nodes.push((id, node));
        }
    }

    /// Push the root node to start a new frame.
    fn begin_frame(&mut self, window_title: Option<&SharedString>) {
        self.all_nodes.clear();
        self.ids_stack.clear();
        self.nodes_stack.clear();
        self.seen_ids.clear();
        self.content.clear();
        self.extents.clear();
        self.provisional.clear();
        self.provisional_focus = None;
        self.field = None;
        self.bare = false;
        self.synthetic.clear();
        self.non_modal.clear();
        self.texts.clear();
        #[cfg(debug_assertions)]
        self.node_info.clear();
        let mut root_node = accesskit::Node::new(accesskit::Role::Window);
        if let Some(title) = window_title {
            root_node.set_label(title.to_string());
        }

        self.ids_stack.push(ROOT_NODE_ID);
        self.content.push(None);
        self.nodes_stack.push(root_node);
        self.focus = None;
        self.active_descendant = None;
    }

    /// Returns whether a node with the given ID has been pushed in this frame.
    pub(crate) fn has_node(&self, id: NodeId) -> bool {
        id == ROOT_NODE_ID || self.seen_ids.contains(&id)
    }

    /// Returns whether `id` is the node currently reported as focused.
    pub(crate) fn node_is_focused(&self, id: NodeId) -> bool {
        self.focus == Some(id)
    }

    pub(crate) fn focus_is_ancestor_of_current(&self) -> bool {
        let Some(focus) = self.focus else {
            return false;
        };

        // The current node is on top of the stack; everything below it is an
        // ancestor.
        let ancestor_count = self.ids_stack.len().saturating_sub(1);
        self.ids_stack[..ancestor_count].contains(&focus)
    }

    pub(crate) fn set_active_descendant(&mut self, id: NodeId) {
        if self
            .active_descendant
            .is_some_and(|existing| existing != id)
        {
            if cfg!(debug_assertions) {
                panic!("active descendant claimed by multiple nodes in one frame");
            } else {
                log::warn!(
                    "a11y: multiple nodes claimed the active descendant this frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.active_descendant = Some(id);
    }

    pub(crate) fn set_focus(&mut self, id: NodeId) {
        if self.focus.is_some() {
            if cfg!(debug_assertions) {
                panic!("set_focus called more than once in a single frame");
            } else {
                log::warn!(
                    "a11y: set_focus called more than once in a single frame; \
                     using last-wins ({id:?})"
                );
            }
        }
        self.focus = Some(id);
    }

    fn finalize(&mut self) -> TreeUpdate {
        // Stack should contain only the root node
        debug_assert_eq!(self.ids_stack.len(), 1);
        debug_assert_eq!(self.ids_stack[0], ROOT_NODE_ID);

        if self.ids_stack.len() != 1 {
            log::error!(
                "a11y: Stack imbalance at end of frame: expected 1 (root), got {}. \
                 Some elements may have pushed without popping.",
                self.ids_stack.len()
            );
        }

        // Pop remaining nodes (should just be the root).
        while !self.ids_stack.is_empty() {
            if let (Some(id), Some(node)) = (self.ids_stack.pop(), self.nodes_stack.pop()) {
                self.all_nodes.push((id, node));
            }
        }

        let focus = match self.active_descendant {
            Some(id) if self.has_node(id) => id,
            Some(id) => {
                if cfg!(debug_assertions) {
                    panic!("active_descendant set to {id:?}, which is not in the tree");
                } else {
                    log::warn!("active_descendant set to {id:?}, which is not in the tree");
                    self.focus.unwrap_or(ROOT_NODE_ID)
                }
            }

            _ => self.focus.unwrap_or(ROOT_NODE_ID),
        };

        let nodes = std::mem::take(&mut self.all_nodes);
        let update = TreeUpdate {
            nodes,
            tree: Some(accesskit::TreeInfo::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus,
        };

        Self::repair_tree_update(update)
    }

    /// Accesskit panics on invalid [`TreeUpdate`]s. This function defensively
    /// checks invariants that accesskit panics on, and tries to fix them.
    fn repair_tree_update(mut update: TreeUpdate) -> TreeUpdate {
        let node_ids: FxHashSet<NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();

        // Focus must point to a node in the tree.
        if !node_ids.contains(&update.focus) {
            log::error!(
                "a11y: Focused node {:?} is not in the tree ({} nodes). \
                 Falling back to root. This is a bug in the a11y tree builder.",
                update.focus,
                update.nodes.len()
            );
            update.focus = ROOT_NODE_ID;
        }

        // Every child reference must point to a node in the update.
        for (id, node) in &mut update.nodes {
            let has_invalid_child = node
                .children()
                .iter()
                .any(|child_id| !node_ids.contains(child_id));
            if has_invalid_child {
                let children = node.children();
                let invalid_count = children
                    .iter()
                    .filter(|child_id| !node_ids.contains(child_id))
                    .count();
                log::error!(
                    "a11y: Node {:?} references {} children not present in the tree. \
                     Stripping invalid child references.",
                    id,
                    invalid_count
                );
                let valid: Vec<NodeId> = children
                    .iter()
                    .copied()
                    .filter(|child_id| node_ids.contains(child_id))
                    .collect();
                node.set_children(valid);
            }
        }

        update
    }
}

#[cfg(test)]
mod tests {
    // Import specific items rather than glob-importing `super`, which would pull
    // in gpui's own `test` attribute macro and shadow the standard one.
    use super::{A11y, A11yNodeBuilder, ROOT_NODE_ID};
    use crate::FocusId;
    use accesskit::{NodeId, Role};
    use std::sync::{Arc, atomic::AtomicBool};

    fn test_node() -> accesskit::Node {
        accesskit::Node::new(Role::GenericContainer)
    }

    fn new_builder() -> A11yNodeBuilder {
        let mut builder = A11yNodeBuilder::new();
        builder.begin_frame(None);
        builder
    }

    fn new_a11y() -> A11y {
        let mut a11y = A11y::new(Arc::new(AtomicBool::new(true)), Default::default(), false, None);
        a11y.begin_frame();
        a11y
    }

    #[test]
    fn accessibility_enabled_is_independent_of_activation() {
        for force_disabled in [false, true] {
            for active in [false, true] {
                let flag = Arc::new(AtomicBool::new(active));
                let mut a11y = A11y::new(flag, Default::default(), force_disabled, None);
                a11y.sync_active_flag();

                assert_eq!(a11y.is_enabled(), !force_disabled);
                assert_eq!(a11y.is_active(), !force_disabled && active);
            }
        }
    }

    #[test]
    fn active_descendant_honored_when_container_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(item, test_node()));

        // The item is on top of the stack; the focused container is its
        // ancestor, so the claim is honored.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // container
        let update = builder.finalize();
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_honored_for_deep_descendant() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let group = NodeId(2);
        let item = NodeId(3);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);
        assert!(builder.push(group, test_node()));
        assert!(builder.push(item, test_node()));

        // The item is a grandchild of the focused container; depth doesn't
        // matter, the focused ancestor is still on the stack.
        assert!(builder.focus_is_ancestor_of_current());
        builder.set_active_descendant(item);

        builder.pop(); // item
        builder.pop(); // group
        builder.pop(); // container
        let update = builder.finalize();
        assert_eq!(update.focus, item);
    }

    #[test]
    fn active_descendant_ignored_when_focus_in_other_subtree() {
        let mut builder = new_builder();
        let focused_container = NodeId(1);
        let focused_leaf = NodeId(2);
        let other_container = NodeId(3);
        let other_item = NodeId(4);

        // First subtree holds real focus.
        assert!(builder.push(focused_container, test_node()));
        assert!(builder.push(focused_leaf, test_node()));
        builder.set_focus(focused_leaf);
        builder.pop(); // focused_leaf
        builder.pop(); // focused_container

        // Second subtree: its item would claim the active descendant, but the
        // focus is not on any of its ancestors, so the gate rejects it.
        assert!(builder.push(other_container, test_node()));
        assert!(builder.push(other_item, test_node()));
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop(); // other_item
        builder.pop(); // other_container

        let update = builder.finalize();
        assert_eq!(update.focus, focused_leaf);
    }

    #[test]
    fn active_descendant_ignored_when_nothing_focused() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        assert!(builder.push(item, test_node()));

        // Nothing is focused (focus defaults to the root window node), so the
        // gate rejects the claim.
        assert!(!builder.focus_is_ancestor_of_current());
        builder.pop();
        builder.pop();

        let update = builder.finalize();
        assert_eq!(update.focus, ROOT_NODE_ID);
    }

    #[test]
    fn regular_focus_used_when_no_active_descendant() {
        let mut builder = new_builder();
        let focused = NodeId(1);

        assert!(builder.push(focused, test_node()));
        builder.set_focus(focused);
        builder.pop();

        let update = builder.finalize();
        assert_eq!(update.focus, focused);
    }

    #[test]
    fn focus_is_ancestor_excludes_self_and_non_ancestors() {
        let mut builder = new_builder();
        let container = NodeId(1);
        let item = NodeId(2);

        assert!(builder.push(container, test_node()));
        builder.set_focus(container);

        // With the focused container itself on top, it is not its own (strict)
        // ancestor, so the gate is false.
        assert!(!builder.focus_is_ancestor_of_current());

        assert!(builder.push(item, test_node()));
        // Now the focused container is a strict ancestor of the item on top.
        assert!(builder.focus_is_ancestor_of_current());

        builder.pop();
        builder.pop();
    }

    // The double-claim guard panics only in debug builds; in release it falls
    // back to last-wins with a warning.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn multiple_active_descendant_claims_panic_in_debug() {
        let mut builder = new_builder();
        builder.set_active_descendant(NodeId(1));
        builder.set_active_descendant(NodeId(2));
    }

    // Setting focus twice in one frame means two elements both claimed window
    // focus; that panics in debug and falls back to last-wins in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "set_focus called more than once")
    )]
    fn setting_focus_twice_panics_in_debug() {
        let mut builder = new_builder();
        builder.set_focus(NodeId(1));
        builder.set_focus(NodeId(2));
    }

    // Focusing a node that was never registered as focusable is a bug: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "was not registered with set_focusable")
    )]
    fn set_focus_without_set_focusable() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        // set_focusable was never called for `node`.
        a11y.set_focus(node);
    }

    // The focused node cannot also be its own active descendant: panic in
    // debug, warn in release.
    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "on the focused node"))]
    fn set_active_descendant_on_focused_node() {
        let mut a11y = new_a11y();
        let node = NodeId(1);
        assert!(a11y.nodes.push(node, test_node()));
        a11y.set_focusable(node, FocusId::default());
        a11y.set_focus(node);
        a11y.set_active_descendant(node);
    }

    // Two sibling children of a focused container both claim the active
    // descendant (both pass the focus gate). The second claim is a bug: panic
    // in debug, last-wins + warn in release.
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "active descendant claimed by multiple nodes")
    )]
    fn two_siblings_claiming_active_descendant() {
        let mut a11y = new_a11y();
        let container = NodeId(1);
        let first = NodeId(2);
        let second = NodeId(3);

        assert!(a11y.nodes.push(container, test_node()));
        a11y.set_focusable(container, FocusId::default());
        a11y.set_focus(container);

        assert!(a11y.nodes.push(first, test_node()));
        a11y.set_active_descendant(first);
        a11y.nodes.pop(); // first

        assert!(a11y.nodes.push(second, test_node()));
        a11y.set_active_descendant(second);
        a11y.nodes.pop(); // second

        a11y.nodes.pop(); // container
    }

    // Node A is focused; node C (a child of the unfocused node B) claims the
    // active descendant. The final tree must still report A as focused.
    #[test]
    fn active_descendant_in_unfocused_subtree_keeps_real_focus() {
        let mut a11y = new_a11y();
        let a = NodeId(1);
        let b = NodeId(2);
        let c = NodeId(3);

        assert!(a11y.nodes.push(a, test_node()));
        a11y.set_focusable(a, FocusId::default());
        a11y.set_focus(a);
        a11y.nodes.pop(); // a

        assert!(a11y.nodes.push(b, test_node()));
        assert!(a11y.nodes.push(c, test_node()));
        a11y.set_active_descendant(c);
        a11y.nodes.pop(); // c
        a11y.nodes.pop(); // b

        let update = a11y.end_frame(Default::default(), &[], true).unwrap();
        assert_eq!(update.focus, a);
    }
}
