use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::iter;
use std::rc::Rc;

use gpui::{AnyWindowHandle, App, Bounds, EntityId, Global, Pixels, Window};

use super::element::{Slot, WindowHost};
use super::value::{Layer, NativeDispatch, NativeHandler, NativeValue, ValueKind};

/// Runs inside the platform's event callback, while transient values such as a clicked path item
/// still exist.
pub type Read<Sender> = Rc<dyn Fn(&Sender) -> Box<dyn Any>>;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Edge {
    Above,
    Below,
}

/// The view tree a hosting platform puts its native views in, one per window.
///
/// [`Host`] decides what changes each frame; a `Surface` only carries it out, on the UI thread.
/// Every slot is a clipping container holding one platform view. Containers live in the
/// [`Layer`] views or in a caller-given parent, and focus runs from [`Surface::terminus`]
/// through the views in paint order and back.
pub trait Surface: Sized + 'static {
    type View: Clone;
    /// What a platform event callback is handed, read by a [`Read`] before the handler runs.
    type Sender: ?Sized + 'static;

    fn new(window: &mut Window, cx: &mut App, dispatch: Rc<Dispatch<Self::Sender>>) -> Self;
    /// The window closed: detach everything this surface added to it.
    fn release(&self);
    fn reader(kind: ValueKind) -> Read<Self::Sender>;

    fn layer(&self, layer: Layer) -> &Self::View;
    /// Takes focus after the last hosted view and hands it back to GPUI.
    fn terminus(&self) -> &Self::View;
    fn clip(&self, frame: Bounds<Pixels>) -> Self::View;
    fn same(a: &Self::View, b: &Self::View) -> bool;

    /// Adds `child` on top of `parent`'s children.
    fn add(&self, parent: &Self::View, child: &Self::View);
    /// Moves or adds `child` next to `sibling`, or to the `edge` end of `parent` without one.
    fn insert(
        &self,
        parent: &Self::View,
        child: &Self::View,
        edge: Edge,
        sibling: Option<&Self::View>,
    );
    fn remove(&self, view: &Self::View);
    fn set_frame(&self, view: &Self::View, frame: Bounds<Pixels>);
    fn set_hidden(&self, view: &Self::View, hidden: bool);
    fn set_alpha(&self, view: &Self::View, alpha: f32);
    fn link_focus(&self, from: &Self::View, to: Option<&Self::View>);
}

struct Entry<Sender: ?Sized> {
    owner: u64,
    read: Read<Sender>,
    handler: NativeDispatch,
}

/// The handlers platform events are routed to, keyed by the tag the platform view carries.
pub struct Dispatch<Sender: ?Sized> {
    table: RefCell<HashMap<u64, Entry<Sender>>>,
}

impl<Sender: ?Sized> Default for Dispatch<Sender> {
    fn default() -> Self {
        Self {
            table: RefCell::default(),
        }
    }
}

impl<Sender: ?Sized> Dispatch<Sender> {
    pub fn route(&self, tag: u64) -> Option<(Read<Sender>, NativeDispatch)> {
        self.table
            .borrow()
            .get(&tag)
            .map(|entry| (entry.read.clone(), entry.handler.clone()))
    }
}

struct Pooled<S: Surface> {
    clip: S::View,
    view: S::View,
    typed: Box<dyn Any>,
    layer: Layer,
    parent: Option<S::View>,
    clip_frame: Bounds<Pixels>,
    view_frame: Bounds<Pixels>,
    hidden: bool,
    alpha: f32,
    generation: u64,
}

struct HostState<S: Surface> {
    surface: S,
    dispatch: Rc<Dispatch<S::Sender>>,
    slots: HashMap<u64, Pooled<S>>,
    order: Vec<u64>,
    last_order: Vec<u64>,
    created: Vec<u64>,
    kept: HashMap<EntityId, (Vec<u64>, u64)>,
    generation: u64,
    alpha: f32,
    occluder: Option<Bounds<Pixels>>,
}

impl<S: Surface> HostState<S> {
    fn container(&self, key: &u64) -> &S::View {
        let slot = &self.slots[key];
        slot.parent
            .as_ref()
            .unwrap_or_else(|| self.surface.layer(slot.layer))
    }
}

/// A window's hosted views: claimed by key while painting, retired by [`Host::commit`] when a
/// frame passes without them.
pub struct Host<S: Surface>(Rc<RefCell<HostState<S>>>);

impl<S: Surface> Clone for Host<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

struct Hosts<S: Surface>(HashMap<AnyWindowHandle, Host<S>>);

impl<S: Surface> Default for Hosts<S> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<S: Surface> Global for Hosts<S> {}

impl<S: Surface> WindowHost for Host<S> {
    fn get(window: &mut Window, cx: &mut App) -> Self {
        Host::get(window, cx)
    }
}

/// The slots a platform may look up its own views in, for probes that read its tree back.
pub struct Slots<'a, S: Surface>(&'a HashMap<u64, Pooled<S>>);

impl<S: Surface> Slots<'_, S> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn by_clip(&self, view: &S::View) -> Option<u64> {
        self.find(|slot| S::same(&slot.clip, view))
    }

    pub fn by_view(&self, view: &S::View) -> Option<u64> {
        self.find(|slot| S::same(&slot.view, view))
    }

    fn find(&self, matches: impl Fn(&Pooled<S>) -> bool) -> Option<u64> {
        self.0
            .iter()
            .find_map(|(key, slot)| matches(slot).then_some(*key))
    }
}

impl<S: Surface> Host<S> {
    pub fn get(window: &mut Window, cx: &mut App) -> Self {
        let handle = window.window_handle();
        if let Some(host) = cx
            .try_global::<Hosts<S>>()
            .and_then(|hosts| hosts.0.get(&handle))
            .cloned()
        {
            return host;
        }
        let dispatch = Rc::new(Dispatch::default());
        let host = Self::from_surface(S::new(window, cx, dispatch.clone()), dispatch);
        if cx.try_global::<Hosts<S>>().is_none() {
            // A surface can hold the window's own view, so an unreleased host keeps it alive.
            cx.on_window_closed(|cx, closed| {
                cx.default_global::<Hosts<S>>().0.retain(|handle, host| {
                    let open = handle.window_id() != closed;
                    if !open {
                        host.release();
                    }
                    open
                });
            })
            .detach();
        }
        cx.default_global::<Hosts<S>>()
            .0
            .insert(handle, host.clone());
        host
    }

    pub(crate) fn from_surface(surface: S, dispatch: Rc<Dispatch<S::Sender>>) -> Self {
        Self(Rc::new(RefCell::new(HostState {
            surface,
            dispatch,
            slots: HashMap::new(),
            order: Vec::new(),
            last_order: Vec::new(),
            created: Vec::new(),
            kept: HashMap::new(),
            generation: 1,
            alpha: 1.,
            occluder: None,
        })))
    }

    fn release(&self) {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        state.surface.release();
        state.dispatch.table.borrow_mut().clear();
        state.slots.clear();
    }

    pub fn len(&self) -> usize {
        self.0.borrow().slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn inspect<R>(&self, read: impl FnOnce(&S, Slots<'_, S>) -> R) -> R {
        let state = self.0.borrow();
        read(&state.surface, Slots(&state.slots))
    }

    /// The view at `key` this frame, made by `new` unless one of type `T` is already in place in
    /// the same layer and parent. Paint order is left to [`Host::record`].
    pub fn claim<T: Clone + 'static>(
        &self,
        key: u64,
        layer: Layer,
        parent: Option<&S::View>,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        new: impl FnOnce(&S) -> (T, S::View),
    ) -> T {
        let state = &mut *self.0.borrow_mut();
        let clip_frame = bounds.intersect(&mask);
        let view_frame = bounds - clip_frame.origin;
        let hidden = clip_frame.is_empty()
            || state
                .occluder
                .is_some_and(|occluder| occluder.intersects(&clip_frame));

        let rebuild = state.slots.get(&key).is_some_and(|slot| {
            slot.layer != layer
                || !slot.typed.is::<T>()
                || !match (&slot.parent, parent) {
                    (None, None) => true,
                    (Some(held), Some(parent)) => S::same(held, parent),
                    _ => false,
                }
        });
        if rebuild {
            let slot = state.slots.remove(&key).unwrap();
            state.surface.remove(&slot.clip);
        }
        if !state.slots.contains_key(&key) {
            let surface = &state.surface;
            let clip = surface.clip(clip_frame);
            let (typed, view) = new(surface);
            surface.add(&clip, &view);
            surface.add(parent.unwrap_or_else(|| surface.layer(layer)), &clip);
            let pooled = Pooled {
                clip,
                view,
                typed: Box::new(typed),
                layer,
                parent: parent.cloned(),
                clip_frame,
                view_frame: Bounds::default(),
                hidden: false,
                alpha: 1.,
                generation: 0,
            };
            state.slots.insert(key, pooled);
            state.created.push(key);
        }
        let surface = &state.surface;
        let slot = state.slots.get_mut(&key).expect("inserted above");

        // Diffed against the last write, not read back: a platform may round what it was given.
        if slot.clip_frame != clip_frame {
            surface.set_frame(&slot.clip, clip_frame);
            slot.clip_frame = clip_frame;
        }
        if slot.view_frame != view_frame {
            surface.set_frame(&slot.view, view_frame);
            slot.view_frame = view_frame;
        }
        if slot.hidden != hidden {
            surface.set_hidden(&slot.clip, hidden);
            slot.hidden = hidden;
        }
        if slot.alpha != state.alpha {
            surface.set_alpha(&slot.clip, state.alpha);
            slot.alpha = state.alpha;
        }
        slot.generation = state.generation;

        slot.typed
            .downcast_ref::<T>()
            .expect("slot type was checked above")
            .clone()
    }

    /// Stacks `key` above everything recorded before it this frame and links it into focus order.
    pub fn record(&self, key: u64) {
        self.0.borrow_mut().order.push(key);
    }

    pub fn on_change(&self, key: u64, kind: ValueKind, handler: Option<NativeHandler>) {
        self.on_change_channel(key, key, kind, handler);
    }

    pub(crate) fn on_change_channel(
        &self,
        owner: u64,
        tag: u64,
        kind: ValueKind,
        handler: Option<NativeHandler>,
    ) {
        let dispatch = handler.map(|handler| -> NativeDispatch {
            Rc::new(move |value, window, cx| {
                if let Ok(value) = value.downcast::<NativeValue>() {
                    handler(*value, window, cx);
                }
            })
        });
        self.on_event_channel(owner, tag, S::reader(kind), dispatch);
    }

    pub fn on_event(&self, key: u64, read: Read<S::Sender>, handler: Option<NativeDispatch>) {
        self.on_event_channel(key, key, read, handler);
    }

    /// Routes events tagged `tag` to `handler` until `owner` retires.
    pub fn on_event_channel(
        &self,
        owner: u64,
        tag: u64,
        read: Read<S::Sender>,
        handler: Option<NativeDispatch>,
    ) {
        let state = self.0.borrow();
        let mut table = state.dispatch.table.borrow_mut();
        match handler {
            Some(handler) => {
                table.insert(
                    tag,
                    Entry {
                        owner,
                        read,
                        handler,
                    },
                );
            }
            None => {
                table.remove(&tag);
            }
        }
    }

    pub(crate) fn placed(&self) -> usize {
        self.0.borrow().order.len()
    }

    /// The latest view placed this frame that `pick` answers for.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn last_placed<R>(&self, mut pick: impl FnMut(&S::View) -> Option<R>) -> Option<R> {
        let state = self.0.borrow();
        state
            .order
            .iter()
            .rev()
            .find_map(|key| state.slots.get(key).and_then(|slot| pick(&slot.view)))
    }

    pub(crate) fn alpha(&self) -> f32 {
        self.0.borrow().alpha
    }

    pub(crate) fn set_alpha(&self, alpha: f32) {
        self.0.borrow_mut().alpha = alpha;
    }

    /// Views claimed while set are hidden where they meet it: what a sheet drawn over them
    /// would otherwise sit under.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn set_occluder(&self, occluder: Option<Bounds<Pixels>>) {
        self.0.borrow_mut().occluder = occluder;
    }

    /// A cached view that placed nothing replayed its last paint: its views stay placed.
    pub(crate) fn keep(&self, owner: EntityId, from: usize, fresh: bool) {
        let HostState {
            surface,
            slots,
            order,
            kept,
            generation,
            alpha,
            occluder,
            ..
        } = &mut *self.0.borrow_mut();
        if fresh || order.len() > from {
            kept.insert(owner, (order[from..].to_vec(), *generation));
            return;
        }
        let Some((keys, seen)) = kept.get_mut(&owner) else {
            return;
        };
        *seen = *generation;
        for key in keys.iter() {
            if let Some(slot) = slots.get_mut(key) {
                slot.generation = *generation;
                order.push(*key);
                // A sheet opened or closed over a replayed view still covers or dims it.
                let hidden = slot.clip_frame.is_empty()
                    || occluder.is_some_and(|occluder| occluder.intersects(&slot.clip_frame));
                if slot.hidden != hidden {
                    surface.set_hidden(&slot.clip, hidden);
                    slot.hidden = hidden;
                }
                if slot.alpha != *alpha {
                    surface.set_alpha(&slot.clip, *alpha);
                    slot.alpha = *alpha;
                }
            }
        }
    }

    /// Ends the frame: retires what was not claimed, then restacks and relinks only what moved.
    pub fn commit(&self) {
        let state = &mut *self.0.borrow_mut();
        let generation = state.generation;

        let mut retired = HashSet::new();
        let surface = &state.surface;
        state.slots.retain(|key, slot| {
            let keep = slot.generation == generation;
            if !keep {
                surface.remove(&slot.clip);
                retired.insert(*key);
            }
            keep
        });
        if !retired.is_empty() {
            state
                .dispatch
                .table
                .borrow_mut()
                .retain(|_, entry| !retired.contains(&entry.owner));
        }

        let created: HashSet<u64> = std::mem::take(&mut state.created).into_iter().collect();
        if !created.is_empty() || state.order != state.last_order {
            restack(state, &created);
        }

        state.kept.retain(|_, (_, seen)| *seen == generation);
        std::mem::swap(&mut state.order, &mut state.last_order);
        state.order.clear();
        state.generation += 1;
    }
}

impl<S: Surface> Slot<'_, Host<S>> {
    pub fn on_change(&self, kind: ValueKind, handler: Option<NativeHandler>) {
        self.host.on_change(self.key, kind, handler);
    }

    pub fn on_event(&self, read: Read<S::Sender>, handler: Option<NativeDispatch>) {
        self.host.on_event(self.key, read, handler);
    }
}

fn restack<S: Surface>(state: &HostState<S>, created: &HashSet<u64>) {
    let surface = &state.surface;
    let new = |key: &u64| created.contains(key);
    let order = &state.order;
    let survivors = state
        .last_order
        .iter()
        .filter(|key| state.slots.contains_key(key) && !new(key));
    if survivors.eq(order.iter().filter(|key| !new(key))) {
        for (at, key) in order.iter().enumerate().filter(|(_, key)| new(key)) {
            let home = state.container(key);
            let sibling = |other: &u64| S::same(state.container(other), home);
            let Some((edge, neighbour)) = anchor(order, at, sibling, new) else {
                continue;
            };
            let neighbour = &state.slots[&neighbour].clip;
            surface.insert(home, &state.slots[key].clip, edge, Some(neighbour));
        }
    } else {
        for key in order {
            surface.insert(
                state.container(key),
                &state.slots[key].clip,
                Edge::Above,
                None,
            );
        }
    }

    // Platforms relink no focus loop when a view leaves it: every link that differs is set.
    let before: HashSet<_> = links(&state.last_order).collect();
    let fresh = |key: Option<u64>| key.is_some_and(|key| new(&key));
    let view = |key: Option<u64>| -> &S::View {
        key.map_or(surface.terminus(), |key| &state.slots[&key].view)
    };
    for (from, to) in links(order) {
        if !before.contains(&(from, to)) || fresh(from) || fresh(to) {
            let next = (to.is_some() || !order.is_empty()).then(|| view(to));
            surface.link_focus(view(from), next);
        }
    }
}

/// Focus order as `(from, to)` pairs, `None` standing for the terminus at both ends.
fn links(order: &[u64]) -> impl Iterator<Item = (Option<u64>, Option<u64>)> + '_ {
    let keys = order.iter().copied().map(Some);
    iter::once(None)
        .chain(keys.clone())
        .zip(keys.chain(iter::once(None)))
}

fn anchor(
    order: &[u64],
    at: usize,
    sibling: impl Fn(&u64) -> bool,
    new: impl Fn(&u64) -> bool,
) -> Option<(Edge, u64)> {
    if let Some(below) = order[..at].iter().rev().find(|key| sibling(key)) {
        return Some((Edge::Above, *below));
    }
    // `add` left each view created this frame topmost, wherever it belongs.
    let above = order[at + 1..]
        .iter()
        .find(|key| sibling(key) && !new(key))?;
    Some((Edge::Below, *above))
}

#[cfg(test)]
mod tests;
