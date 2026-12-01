//! GPUI's accessibility tree, kept for the realizer's mirror (design 3.6, stage 2). GPUI sends
//! incremental AccessKit updates while an accessibility service is on; this applies them and
//! hands the realizer a flat list in GPUI's reading order, which it writes into the frame batch
//! with the hosted controls interleaved, so TalkBack reads GPUI's text and the controls as one
//! tree. Nothing is built while no service is on.

use gpui::{
    A11yCallbacks, Bounds, Pixels,
    accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate},
    point, px, size,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

/// One GPUI node as the mirror shows it.
#[derive(Clone, Debug)]
pub struct MirrorNode {
    /// AccessKit's id, which actions name.
    pub id: u64,
    /// In GPUI pixels (dp), window coordinates.
    pub bounds: Bounds<Pixels>,
    pub node: Node,
    pub focused: bool,
}

#[derive(Default)]
pub(crate) struct A11y {
    callbacks: RefCell<Option<A11yCallbacks>>,
    active: Cell<bool>,
    nodes: RefCell<HashMap<NodeId, Node>>,
    root: Cell<Option<NodeId>>,
    focus: Cell<Option<NodeId>>,
    dirty: Cell<bool>,
}

impl A11y {
    pub(crate) fn init(&self, callbacks: A11yCallbacks) {
        *self.callbacks.borrow_mut() = Some(callbacks);
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.get()
    }

    /// An accessibility service came or went. Coming, GPUI hands back its first tree and draws
    /// a frame with the full one; going, the tree is dropped.
    pub(crate) fn set_active(&self, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        let callbacks = self.callbacks.borrow();
        let Some(callbacks) = callbacks.as_ref() else {
            return;
        };
        if active {
            if let Some(update) = (callbacks.activation)() {
                self.apply(update);
            }
        } else {
            (callbacks.deactivation)();
            self.nodes.borrow_mut().clear();
            self.root.set(None);
            self.dirty.set(true);
        }
    }

    pub(crate) fn update(&self, update: TreeUpdate) {
        if self.active.get() {
            self.apply(update);
        }
    }

    fn apply(&self, update: TreeUpdate) {
        if update.tree_id != TreeId::ROOT {
            return;
        }
        if let Some(tree) = &update.tree {
            self.root.set(Some(tree.root));
        }
        self.focus.set(Some(update.focus));
        let mut nodes = self.nodes.borrow_mut();
        for (id, node) in update.nodes {
            nodes.insert(id, node);
        }
        self.dirty.set(true);
    }

    /// GPUI asked to perform `action` on node `id`, with an optional text argument.
    pub(crate) fn action(&self, id: u64, action: Action, value: Option<String>) {
        if !self.active.get() {
            return;
        }
        let callbacks = self.callbacks.borrow();
        if let Some(callbacks) = callbacks.as_ref() {
            (callbacks.action)(ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: NodeId(id),
                data: value.map(|value| ActionData::Value(value.into())),
            });
        }
    }

    /// The tree in reading order, once per change; `None` when nothing changed. `scale` turns
    /// AccessKit's physical pixels into dp. Unreachable nodes are pruned.
    pub(crate) fn take_mirror(&self, scale: f32) -> Option<Vec<MirrorNode>> {
        if !self.dirty.replace(false) {
            return None;
        }
        let mut nodes = self.nodes.borrow_mut();
        let Some(root) = self.root.get() else {
            return Some(Vec::new());
        };
        let focus = self.focus.get();
        let scale = scale.max(f32::EPSILON);
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = nodes.get(&id) else {
                continue;
            };
            if node.is_hidden() {
                continue;
            }
            stack.extend(node.children().iter().rev().copied());
            if id == root || !shows(node) {
                continue;
            }
            let Some(rect) = node.bounds() else {
                continue;
            };
            out.push(MirrorNode {
                id: id.0,
                bounds: Bounds::new(
                    point(px(rect.x0 as f32 / scale), px(rect.y0 as f32 / scale)),
                    size(
                        px((rect.x1 - rect.x0) as f32 / scale),
                        px((rect.y1 - rect.y0) as f32 / scale),
                    ),
                ),
                node: node.clone(),
                focused: focus == Some(id),
            });
        }
        nodes.retain(|id, _| seen.contains(id));
        Some(out)
    }
}

/// Whether TalkBack has anything to say about `node`: a role worth naming, or a name.
fn shows(node: &Node) -> bool {
    let named = node.label().is_some_and(|label| !label.is_empty())
        || node.value().is_some_and(|value| !value.is_empty());
    let role = !matches!(
        node.role(),
        Role::Unknown | Role::GenericContainer | Role::Window | Role::Pane | Role::Group
    );
    named || (role && node.role() != Role::Label)
}
