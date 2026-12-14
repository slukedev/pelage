//! The Android [`Surface`]: hosted controls are nodes in a Compose tree Kotlin keeps, and every
//! change `Host` makes is written into the frame's batch instead of mutating views (design 1.6).
//! The batch goes to Kotlin from the same Choreographer frame GPUI drew, and Kotlin applies it
//! before Compose places, so a control and the content around it move together.
//!
//! Props are diffed against a per-node shadow of what Kotlin shows ([`Props`]); nothing is read
//! back over JNI. Events come back through [`Shared::deliver`]: stale ones are dropped, and
//! handlers run a turn later, never inside the JNI call.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

use gpui::{App, Bounds, Pixels, Point, Style, Window, px, size};

pub(crate) use crate::core::element::hosted_element;
use crate::core::host::{Dispatch, Edge, Host, Read, Surface};
pub use crate::core::value::{Layer, NativeDispatch, NativeValue, ValueKind};
use crate::platform::android::batch::{
    BatchWriter, Kind, Payload, Prop, PropsWriter, ScrollRegion, decode_events,
};
#[cfg(target_os = "android")]
use crate::platform::android::measure_cache::MeasureCache;

#[cfg(test)]
mod tests;

#[cfg(target_os = "android")]
use log::error;
#[cfg(not(target_os = "android"))]
macro_rules! error {
    ($($arg:tt)*) => {
        eprintln!($($arg)*)
    };
}

/// A node in Kotlin's control tree. Ids are minted per window and never reused.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeRef(u64);

impl NodeRef {
    #[cfg(test)]
    pub(crate) fn id(self) -> u64 {
        self.0
    }
}

/// The layer roots and the focus terminus are not nodes Kotlin knows: both layers are its root,
/// `Below` stacked under `Above`, and the terminus is GPUI's surface view.
const ROOT_ABOVE: u64 = u64::MAX;
const ROOT_BELOW: u64 = u64::MAX - 1;
const TERMINUS: u64 = u64::MAX - 2;

/// Z for the root's children: `Below` stacks under every `Above` view, as on the other platforms.
const BELOW_Z: f32 = -1_048_576.;

fn is_root(id: u64) -> bool {
    id == ROOT_ABOVE || id == ROOT_BELOW
}

/// What a platform event hands its [`Read`]: one decoded event, owned.
#[derive(Clone, PartialEq, Debug)]
pub struct NativeEvent {
    pub node: u64,
    pub channel: u16,
    pub payload: EventPayload,
}

/// [`Payload`] with its strings owned, so a handler can keep it.
#[derive(Clone, PartialEq, Debug)]
pub enum EventPayload {
    Bool(bool),
    Int(i64),
    Number(f64),
    Text(String),
    Tap,
    MenuPick(u32),
    MenuClose,
    TextEdit {
        generation: u64,
        selection: (i32, i32),
        text: String,
    },
    Submit(String),
    Cancel,
    Focus(bool),
    Command(String),
    Size {
        width: f32,
        height: f32,
    },
    Color(u32),
    A11yAction {
        target: u64,
        action: u32,
        argument: String,
    },
}

impl From<&Payload<'_>> for EventPayload {
    fn from(payload: &Payload<'_>) -> Self {
        match *payload {
            Payload::Bool(on) => Self::Bool(on),
            Payload::Int(value) => Self::Int(value),
            Payload::Number(value) => Self::Number(value),
            Payload::Text(text) => Self::Text(text.to_owned()),
            Payload::Tap => Self::Tap,
            Payload::MenuPick(index) => Self::MenuPick(index),
            Payload::MenuClose => Self::MenuClose,
            Payload::TextEdit {
                generation,
                selection,
                text,
            } => Self::TextEdit {
                generation,
                selection,
                text: text.to_owned(),
            },
            Payload::Submit(text) => Self::Submit(text.to_owned()),
            Payload::Cancel => Self::Cancel,
            Payload::Focus(gained) => Self::Focus(gained),
            Payload::Command(name) => Self::Command(name.to_owned()),
            Payload::Size { width, height } => Self::Size { width, height },
            Payload::Color(argb) => Self::Color(argb),
            Payload::A11yAction {
                target,
                action,
                argument,
            } => Self::A11yAction {
                target,
                action,
                argument: argument.to_owned(),
            },
        }
    }
}

impl NativeEvent {
    /// The event's value as `kind` asks for it: Kotlin sends each control's natural type, and a
    /// handler that reads another one gets the obvious conversion.
    pub fn value(&self, kind: ValueKind) -> NativeValue {
        let value = match &self.payload {
            EventPayload::Bool(on) | EventPayload::Focus(on) => NativeValue::Bool(*on),
            EventPayload::Int(value) => NativeValue::Int(*value),
            EventPayload::MenuPick(index) => NativeValue::Int(i64::from(*index)),
            EventPayload::Color(argb) => NativeValue::Int(i64::from(*argb)),
            EventPayload::Number(value) => NativeValue::Number(*value),
            EventPayload::Text(text)
            | EventPayload::Submit(text)
            | EventPayload::Command(text)
            | EventPayload::TextEdit { text, .. } => NativeValue::Text(text.clone()),
            EventPayload::Tap
            | EventPayload::MenuClose
            | EventPayload::Cancel
            | EventPayload::Size { .. }
            | EventPayload::A11yAction { .. } => NativeValue::None,
        };
        match (kind, value) {
            (ValueKind::None, _) => NativeValue::None,
            (ValueKind::Bool, NativeValue::Int(value)) => NativeValue::Bool(value != 0),
            (ValueKind::Int, NativeValue::Bool(on)) => NativeValue::Int(i64::from(on)),
            (ValueKind::Number, NativeValue::Int(value)) => NativeValue::Number(value as f64),
            (_, value) => value,
        }
    }
}

pub type NativeRead = Read<NativeEvent>;

fn reader(kind: ValueKind) -> NativeRead {
    thread_local! {
        static CACHE: [OnceCell<NativeRead>; 5] = Default::default();
    }
    CACHE.with(|cache| {
        cache[kind as usize]
            .get_or_init(|| Rc::new(move |event: &NativeEvent| Box::new(event.value(kind))))
            .clone()
    })
}

/// The prop a control's own value event reports, so its shadow follows what Kotlin now shows:
/// a switch flips itself at once, and the app's answer is diffed against the flipped state.
fn reported_prop(kind: Kind, channel: u16) -> Option<Prop> {
    match (kind, channel) {
        (Kind::Switch, 0) => Some(Prop::On),
        (Kind::Button | Kind::Radio, 0) => Some(Prop::On),
        (Kind::Checkbox, 0) => Some(Prop::Checked),
        (Kind::Segmented | Kind::Popup | Kind::Tabs, 0) => Some(Prop::SelectedIndex),
        (Kind::Slider | Kind::Stepper | Kind::Level | Kind::DatePicker, 0) => Some(Prop::Value),
        (
            Kind::TextField
            | Kind::SecureField
            | Kind::SearchField
            | Kind::ComboBox
            | Kind::TextView,
            0,
        ) => Some(Prop::Text),
        (Kind::ColorWell, 0) => Some(Prop::Color),
        _ => None,
    }
}

/// A form row's own value as Kotlin now shows it: a switch row's state, a pop-up row's pick or
/// an entry row's text, so an app that refuses the change gets it turned back.
fn form_row_reported(shadow: &mut PropShadow, payload: &Payload<'_>) -> Option<Prop> {
    match *payload {
        Payload::Bool(on) => {
            shadow.0.insert(Prop::On, Shadow::Bool(on));
            Some(Prop::On)
        }
        Payload::Int(index) => {
            shadow.reported_int(Prop::SelectedIndex, index);
            Some(Prop::SelectedIndex)
        }
        Payload::Text(text) => {
            shadow.reported_text(Prop::Text, text);
            Some(Prop::Text)
        }
        _ => None,
    }
}

/// The last value written for a prop.
#[derive(Clone, PartialEq, Debug)]
#[allow(dead_code, reason = "controls adopt the prop types one at a time")]
enum Shadow {
    Bool(bool),
    Int(i64),
    /// `f32` or `f64` bits, so `-0.0` and NaN compare as written.
    Bits(u64),
    Text(Box<str>),
    /// Lists and menus are compared by hash rather than kept.
    Hash(u64),
}

/// The last value written per prop, and the props a reported change holds: Kotlin already shows
/// the change while the app's handler for it has yet to run, so a frame painted in between
/// would send the app's older value back over it.
#[derive(Default)]
pub(crate) struct PropShadow(HashMap<Prop, Shadow>, HashMap<Prop, u32>);

/// A prop held by a delivered change until its handler has run ([`Shared::release`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Held {
    node: u64,
    prop: Prop,
}

impl PropShadow {
    fn hold(&mut self, prop: Prop) {
        *self.1.entry(prop).or_default() += 1;
    }

    fn release(&mut self, prop: Prop) {
        if let Some(count) = self.1.get_mut(&prop) {
            *count -= 1;
            if *count == 0 {
                self.1.remove(&prop);
            }
        }
    }

    fn held(&self, prop: Prop) -> bool {
        self.1.contains_key(&prop)
    }

    /// Records a value Kotlin now shows on its own, so the app's answer is diffed against it.
    pub(crate) fn reported_int(&mut self, prop: Prop, value: i64) {
        self.0.insert(prop, Shadow::Int(value));
    }

    pub(crate) fn reported_text(&mut self, prop: Prop, value: &str) {
        self.0.insert(prop, Shadow::Text(value.into()));
    }
}

impl PropShadow {
    /// Kotlin now shows `payload` for `prop`. A payload that does not carry the prop's value
    /// forgets it, so the next frame sends the app's value whatever it is.
    fn report(&mut self, prop: Prop, payload: &Payload<'_>) {
        let shown = match *payload {
            Payload::Bool(on) => Shadow::Bool(on),
            Payload::Int(value) => Shadow::Int(value),
            Payload::MenuPick(index) => Shadow::Int(i64::from(index)),
            Payload::Color(argb) => Shadow::Int(i64::from(argb)),
            Payload::Number(value) => Shadow::Bits(value.to_bits()),
            Payload::TextEdit {
                generation, text, ..
            } => {
                self.0.insert(
                    Prop::TextGeneration,
                    Shadow::Int(i64::try_from(generation).unwrap_or(i64::MAX)),
                );
                Shadow::Text(text.into())
            }
            _ => {
                self.0.remove(&prop);
                return;
            }
        };
        self.0.insert(prop, shown);
    }
}

struct Node {
    /// The slot key events route to, 0 for clips.
    key: u64,
    instance: u32,
    kind: Kind,
    /// Kotlin has its `NODE` op.
    announced: bool,
    /// The parent Kotlin holds it under: 0 for the root.
    wire_parent: u64,
    /// The parent in this tree, a layer root included; `None` until added.
    parent: Option<u64>,
    children: Vec<u64>,
    frame: Option<Bounds<Pixels>>,
    hidden: bool,
    alpha: f32,
    shadow: PropShadow,
}

/// One window's control tree and the batch it writes. Main thread only.
pub(crate) struct Tree {
    next_id: u64,
    next_instance: u32,
    nodes: HashMap<u64, Node>,
    roots: [Vec<u64>; 2],
    restacked: HashSet<u64>,
    batch: BatchWriter,
    sequence: u64,
    /// The batch was handed to Kotlin; the next write starts a new one.
    sealed: bool,
    regions: Vec<ScrollRegion>,
    sent_regions: Vec<ScrollRegion>,
}

impl Tree {
    pub(crate) fn new(window: u32) -> Self {
        Self {
            next_id: 1,
            next_instance: 1,
            nodes: HashMap::new(),
            roots: [Vec::new(), Vec::new()],
            restacked: HashSet::new(),
            batch: BatchWriter::new(window),
            sequence: 0,
            sealed: false,
            regions: Vec::new(),
            sent_regions: Vec::new(),
        }
    }

    fn writer(&mut self) -> &mut BatchWriter {
        if self.sealed {
            self.sealed = false;
            self.sequence += 1;
            self.batch.begin(self.sequence);
        }
        &mut self.batch
    }

    /// The batch to hand Kotlin, once: `None` when nothing changed since the last one.
    pub(crate) fn take_batch(&mut self) -> Option<(&[u8], usize)> {
        if self.sealed {
            return None;
        }
        self.sealed = true;
        let capacity = self.batch.storage().1;
        self.batch.finish().map(|bytes| (bytes, capacity))
    }

    fn mint(&mut self, key: u64, kind: Kind) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let instance = self.next_instance;
        self.next_instance = self.next_instance.wrapping_add(1).max(1);
        self.nodes.insert(
            id,
            Node {
                key,
                instance,
                kind,
                announced: false,
                wire_parent: 0,
                parent: None,
                children: Vec::new(),
                frame: None,
                hidden: false,
                alpha: 1.,
                shadow: PropShadow::default(),
            },
        );
        id
    }

    fn clip(&mut self, frame: Bounds<Pixels>) -> u64 {
        let id = self.mint(0, Kind::Clip);
        let node = self.nodes.get_mut(&id).expect("minted");
        node.announced = true;
        node.frame = Some(frame);
        let instance = node.instance;
        let writer = self.writer();
        writer.node(id, instance, Kind::Clip, Layer::Above, None);
        writer.frame(id, frame);
        id
    }

    fn children_mut(&mut self, parent: u64) -> Option<&mut Vec<u64>> {
        match parent {
            ROOT_ABOVE => Some(&mut self.roots[0]),
            ROOT_BELOW => Some(&mut self.roots[1]),
            id => self.nodes.get_mut(&id).map(|node| &mut node.children),
        }
    }

    fn detach(&mut self, child: u64) {
        let Some(parent) = self
            .nodes
            .get_mut(&child)
            .and_then(|node| node.parent.take())
        else {
            return;
        };
        if let Some(children) = self.children_mut(parent) {
            children.retain(|id| *id != child);
        }
    }

    /// Puts `child` under `parent` at `at` (clamped), telling Kotlin about the node or its new
    /// parent if either is news to it.
    fn attach(&mut self, parent: u64, child: u64, at: impl FnOnce(&[u64]) -> usize) {
        if !self.nodes.contains_key(&child) {
            return;
        }
        self.detach(child);
        let Some(children) = self.children_mut(parent) else {
            return;
        };
        let at = at(children).min(children.len());
        children.insert(at, child);
        self.restacked.insert(parent);

        let wire_parent = if is_root(parent) { 0 } else { parent };
        let layer = if parent == ROOT_BELOW {
            Layer::Below
        } else {
            Layer::Above
        };
        let node = self.nodes.get_mut(&child).expect("checked above");
        node.parent = Some(parent);
        let (announced, previous) = (node.announced, node.wire_parent);
        node.announced = true;
        node.wire_parent = wire_parent;
        let (instance, kind, frame) = (node.instance, node.kind, node.frame);
        if !announced {
            let writer = self.writer();
            writer.node(
                child,
                instance,
                kind,
                layer,
                Some(wire_parent).filter(|p| *p != 0),
            );
            if let Some(frame) = frame {
                writer.frame(child, frame);
            }
        } else if previous != wire_parent {
            self.writer()
                .parent(child, Some(wire_parent).filter(|p| *p != 0));
        }
    }

    fn remove(&mut self, id: u64) {
        self.detach(id);
        let mut stack = vec![id];
        let mut announced = false;
        while let Some(next) = stack.pop() {
            if let Some(node) = self.nodes.remove(&next) {
                announced |= next == id && node.announced;
                stack.extend(node.children);
            }
            self.restacked.remove(&next);
        }
        if announced {
            self.writer().remove(id);
        }
    }

    fn set_frame(&mut self, id: u64, frame: Bounds<Pixels>) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        node.frame = Some(frame);
        if node.announced {
            self.writer().frame(id, frame);
        }
    }

    fn announced(&self, id: u64) -> bool {
        self.nodes.get(&id).is_some_and(|node| node.announced)
    }

    fn set_hidden(&mut self, id: u64, hidden: bool) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.hidden = hidden;
        }
        if self.announced(id) {
            self.writer().hidden(id, hidden);
        }
    }

    fn set_alpha(&mut self, id: u64, alpha: f32) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.alpha = alpha;
        }
        if self.announced(id) {
            self.writer().alpha(id, alpha);
        }
    }

    fn link_focus(&mut self, from: u64, to: Option<u64>) {
        if !self.announced(from) {
            return;
        }
        let to = to.filter(|to| self.announced(*to));
        self.writer().focus_next(from, to);
    }

    /// Ends a frame GPUI painted: the z of every child list that changed, and the scroll regions
    /// when they differ from the last ones sent.
    pub(crate) fn finish_frame(&mut self) {
        let mut restacked: Vec<u64> = self.restacked.drain().collect();
        restacked.sort_unstable();
        let mut entries = Vec::new();
        for parent in restacked {
            let base = if parent == ROOT_BELOW { BELOW_Z } else { 0. };
            let children = match parent {
                ROOT_ABOVE => &self.roots[0],
                ROOT_BELOW => &self.roots[1],
                id => match self.nodes.get(&id) {
                    Some(node) => &node.children,
                    None => continue,
                },
            };
            entries.extend(
                children
                    .iter()
                    .enumerate()
                    .filter(|(_, id)| self.nodes.get(id).is_some_and(|node| node.announced))
                    .map(|(at, id)| (*id, base + at as f32)),
            );
        }
        if !entries.is_empty() {
            self.writer().z(entries);
        }
        let regions = std::mem::take(&mut self.regions);
        if !same_regions(&regions, &self.sent_regions) {
            self.writer().scroll_regions(regions.iter().copied());
            self.sent_regions = regions;
        }
    }

    pub(crate) fn scroll_region(&mut self, region: ScrollRegion) {
        if region.bounds.size.width > px(0.) && region.bounds.size.height > px(0.) {
            self.regions.push(region);
        }
    }

    /// Kotlin's tree was made anew (the window moved to a new activity): every node is sent
    /// again, parents first, with its frame, visibility and stacking, and every prop is
    /// forgotten so the next frame writes them all.
    pub(crate) fn resync(&mut self) {
        let mut queue: std::collections::VecDeque<u64> =
            self.roots.iter().flatten().copied().collect();
        let mut order = Vec::new();
        while let Some(id) = queue.pop_front() {
            let Some(node) = self.nodes.get_mut(&id) else {
                continue;
            };
            node.shadow.0.clear();
            if !node.announced {
                continue;
            }
            queue.extend(node.children.iter().copied());
            order.push(id);
        }
        for id in order {
            let node = &self.nodes[&id];
            let layer = if node.parent == Some(ROOT_BELOW) {
                Layer::Below
            } else {
                Layer::Above
            };
            let (instance, kind, frame, hidden, alpha) = (
                node.instance,
                node.kind,
                node.frame,
                node.hidden,
                node.alpha,
            );
            let parent = Some(node.wire_parent).filter(|p| *p != 0);
            let writer = self.writer();
            writer.node(id, instance, kind, layer, parent);
            if let Some(frame) = frame {
                writer.frame(id, frame);
            }
            if hidden {
                writer.hidden(id, true);
            }
            if alpha != 1. {
                writer.alpha(id, alpha);
            }
            self.restacked.insert(id);
        }
        self.restacked.insert(ROOT_ABOVE);
        self.restacked.insert(ROOT_BELOW);
        self.sent_regions.clear();
    }

    /// Everything Kotlin shows for this window goes, as the window closes.
    fn clear(&mut self) {
        let roots: Vec<u64> = self.roots.iter().flatten().copied().collect();
        for id in roots {
            self.remove(id);
        }
        self.nodes.clear();
    }

    /// Writes `id`'s props that differ from what Kotlin last got.
    fn props(&mut self, id: u64, write: impl FnOnce(&mut Props<'_>)) {
        if !self.announced(id) {
            return;
        }
        let sealed = self.sealed;
        if sealed {
            self.writer();
        }
        let Tree { nodes, batch, .. } = self;
        let node = nodes.get_mut(&id).expect("announced above");
        let mut props = Props {
            shadow: &mut node.shadow,
            writer: batch.props(id),
        };
        write(&mut props);
    }

    pub(crate) fn instance_of(&self, id: u64) -> Option<u32> {
        self.nodes.get(&id).map(|node| node.instance)
    }

    /// Every hosted control Kotlin shows, with its frame in window coordinates, for the
    /// accessibility mirror's reading order.
    pub(crate) fn control_frames(&self) -> Vec<(u64, Bounds<Pixels>)> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.announced && reads_as_control(node.kind))
            .filter_map(|(id, node)| {
                let mut frame = node.frame?;
                let mut parent = node.parent;
                while let Some(above) = parent.filter(|id| !is_root(*id)) {
                    let holder = self.nodes.get(&above)?;
                    frame.origin += holder.frame?.origin;
                    parent = holder.parent;
                }
                Some((*id, frame))
            })
            .collect()
    }

    /// Replaces the accessibility mirror Kotlin shows.
    pub(crate) fn write_a11y(&mut self, items: &[crate::platform::android::a11y::Item]) {
        use crate::platform::android::a11y::Item;
        let mut writer = self.writer().a11y();
        for item in items {
            match item {
                Item::Node(entry) => {
                    writer.node(
                        entry.id,
                        entry.bounds,
                        entry.role,
                        entry.states,
                        entry.actions,
                        &entry.name,
                        &entry.value,
                    );
                }
                Item::Control(id) => {
                    writer.control(*id);
                }
            }
        }
    }
}

/// Kinds TalkBack reads as controls; clips and window nodes only hold or route.
fn reads_as_control(kind: Kind) -> bool {
    !matches!(
        kind,
        Kind::Clip
            | Kind::Navigation
            | Kind::KeyCommands
            | Kind::A11yMirror
            | Kind::Dialogs
            | Kind::ContextMenu
    )
}

fn same_regions(a: &[ScrollRegion], b: &[ScrollRegion]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.bounds == b.bounds && a.horizontal == b.horizontal && a.vertical == b.vertical
        })
}

/// One node's props this frame. Each setter writes only when the value differs from the last
/// one written (or reported back by the control), so a steady frame writes nothing.
pub(crate) struct Props<'a> {
    shadow: &'a mut PropShadow,
    writer: PropsWriter<'a>,
}

#[allow(dead_code, reason = "controls adopt the prop types one at a time")]
impl Props<'_> {
    fn changed(&mut self, prop: Prop, value: Shadow) -> bool {
        if self.shadow.held(prop) || self.shadow.0.get(&prop) == Some(&value) {
            return false;
        }
        self.shadow.0.insert(prop, value);
        true
    }

    pub(crate) fn bool(&mut self, prop: Prop, value: bool) -> &mut Self {
        if self.changed(prop, Shadow::Bool(value)) {
            self.writer.bool(prop, value);
        }
        self
    }

    pub(crate) fn i32(&mut self, prop: Prop, value: i32) -> &mut Self {
        if self.changed(prop, Shadow::Int(i64::from(value))) {
            self.writer.i32(prop, value);
        }
        self
    }

    pub(crate) fn i64(&mut self, prop: Prop, value: i64) -> &mut Self {
        if self.changed(prop, Shadow::Int(value)) {
            self.writer.i64(prop, value);
        }
        self
    }

    pub(crate) fn f32(&mut self, prop: Prop, value: f32) -> &mut Self {
        if self.changed(prop, Shadow::Bits(u64::from(value.to_bits()))) {
            self.writer.f32(prop, value);
        }
        self
    }

    pub(crate) fn f64(&mut self, prop: Prop, value: f64) -> &mut Self {
        if self.changed(prop, Shadow::Bits(value.to_bits())) {
            self.writer.f64(prop, value);
        }
        self
    }

    pub(crate) fn str(&mut self, prop: Prop, value: &str) -> &mut Self {
        if !self.shadow.held(prop) && self.shadow.0.get(&prop) != Some(&Shadow::Text(value.into()))
        {
            self.shadow.0.insert(prop, Shadow::Text(value.into()));
            self.writer.str(prop, value);
        }
        self
    }

    pub(crate) fn strs<S: AsRef<str>>(&mut self, prop: Prop, values: &[S]) -> &mut Self {
        let mut hasher = DefaultHasher::new();
        for value in values {
            value.as_ref().hash(&mut hasher);
        }
        values.len().hash(&mut hasher);
        if self.changed(prop, Shadow::Hash(hasher.finish())) {
            self.writer.strs(prop, values.iter().map(AsRef::as_ref));
        }
        self
    }

    pub(crate) fn color(&mut self, prop: Prop, value: gpui::Hsla) -> &mut Self {
        self.argb(prop, crate::platform::android::batch::argb(value))
    }

    pub(crate) fn argb(&mut self, prop: Prop, argb: u32) -> &mut Self {
        if self.changed(prop, Shadow::Int(i64::from(argb))) {
            self.writer.argb(prop, argb);
        }
        self
    }

    fn hashed(&mut self, prop: Prop, value: impl Hash) -> bool {
        self.changed(prop, Shadow::Hash(crate::core::value::hash_of(value)))
    }

    /// Menu entries, their symbols mapped by `symbol` as Kotlin draws them.
    pub(crate) fn menu(
        &mut self,
        prop: Prop,
        entries: &[crate::core::menu::MenuEntry],
        symbol: &dyn Fn(&str) -> &str,
    ) -> &mut Self {
        if self.hashed(prop, entries) {
            self.writer.menu(prop, entries, symbol);
        }
        self
    }

    pub(crate) fn f64_range(&mut self, prop: Prop, start: f64, end: f64) -> &mut Self {
        if self.hashed(prop, (start.to_bits(), end.to_bits())) {
            self.writer.f64_range(prop, start, end);
        }
        self
    }

    pub(crate) fn i32_range(&mut self, prop: Prop, start: i32, end: i32) -> &mut Self {
        if self.hashed(prop, (start, end)) {
            self.writer.i32_range(prop, start, end);
        }
        self
    }

    pub(crate) fn bools(&mut self, prop: Prop, values: &[bool]) -> &mut Self {
        if self.hashed(prop, values) {
            self.writer.bools(prop, values.iter().copied());
        }
        self
    }

    /// A field's text: sent only when it differs from what Kotlin shows, and always with the
    /// generation of the last edit Kotlin reported, so Kotlin drops it while newer typing is in
    /// flight and the app's answer to that typing comes next (design 5.3).
    pub(crate) fn text(&mut self, value: &str) -> &mut Self {
        if self.shadow.held(Prop::Text)
            || self.shadow.0.get(&Prop::Text) == Some(&Shadow::Text(value.into()))
        {
            return self;
        }
        let generation = match self.shadow.0.get(&Prop::TextGeneration) {
            Some(Shadow::Int(generation)) => *generation,
            _ => 0,
        };
        self.shadow
            .0
            .insert(Prop::TextGeneration, Shadow::Int(generation));
        self.shadow.0.insert(Prop::Text, Shadow::Text(value.into()));
        self.writer.i64(Prop::TextGeneration, generation);
        self.writer.str(Prop::Text, value);
        self
    }

    /// `None` resets the prop to the composable's default, once.
    pub(crate) fn opt<T>(
        &mut self,
        prop: Prop,
        value: Option<T>,
        set: impl FnOnce(&mut Self, Prop, T) -> &mut Self,
    ) -> &mut Self {
        match value {
            Some(value) => set(self, prop, value),
            None => {
                if self.shadow.0.remove(&prop).is_some() {
                    self.writer.null(prop);
                }
                self
            }
        }
    }
}

/// What the window's control layer and its surface share: the tree, and where events go.
pub(crate) struct Shared {
    pub(crate) tree: RefCell<Tree>,
    dispatch: Weak<Dispatch<NativeEvent>>,
}

impl Shared {
    pub(crate) fn new(window: u32, dispatch: Weak<Dispatch<NativeEvent>>) -> Self {
        Self {
            tree: RefCell::new(Tree::new(window)),
            dispatch,
        }
    }

    /// Decodes Kotlin's events and hands each live one's handler and value to `run`, which must
    /// defer it: this runs inside a JNI call. A malformed buffer delivers nothing. A change Kotlin
    /// already shows holds its prop, and `run` gets the hold to [`release`](Self::release) once
    /// the handler has run.
    pub(crate) fn deliver(
        &self,
        bytes: &[u8],
        run: &mut dyn FnMut(NativeDispatch, Box<dyn Any>, Option<Held>),
    ) {
        let events = match decode_events(bytes) {
            Ok(events) => events,
            Err(error) => {
                error!("control events refused: {error}");
                return;
            }
        };
        let Some(dispatch) = self.dispatch.upgrade() else {
            return;
        };
        let Ok(mut tree) = self.tree.try_borrow_mut() else {
            error!("control events arrived while the control tree was in use; dropped");
            return;
        };
        let live: Vec<_> = events.live(|id| tree.instance_of(id)).collect();
        let mut runs = Vec::new();
        for event in live {
            let Some(node) = tree.nodes.get_mut(&event.node) else {
                continue;
            };
            let mut reported = reported_prop(node.kind, event.channel);
            if let Some(prop) = reported {
                node.shadow.report(prop, &event.payload);
            }
            if node.kind == Kind::FormRow && event.channel == 0 {
                reported = form_row_reported(&mut node.shadow, &event.payload);
            }
            let tag = node.key ^ u64::from(event.channel);
            let Some((read, handler)) = dispatch.route(tag) else {
                continue;
            };
            let held = reported.map(|prop| {
                node.shadow.hold(prop);
                Held {
                    node: event.node,
                    prop,
                }
            });
            let value = read(&NativeEvent {
                node: event.node,
                channel: event.channel,
                payload: EventPayload::from(&event.payload),
            });
            runs.push((handler, value, held));
        }
        drop(tree);
        for (handler, value, held) in runs {
            run(handler, value, held);
        }
    }

    /// Ends a hold [`deliver`](Self::deliver) took: the change's handler has run, so the next
    /// frame diffs the app's value against what Kotlin shows again.
    /// Returns false when the tree is in use, so the caller tries again a turn later.
    pub(crate) fn release(&self, held: Held) -> bool {
        let Ok(mut tree) = self.tree.try_borrow_mut() else {
            return false;
        };
        if let Some(node) = tree.nodes.get_mut(&held.node) {
            node.shadow.release(held.prop);
        }
        true
    }
}

/// A window's hosted controls as nodes in Kotlin's Compose tree.
pub struct ComposeSurface {
    shared: Rc<Shared>,
    /// Nodes owned by the window rather than an element, by key ([`NativeHost::window_node`]).
    window_nodes: RefCell<HashMap<u64, NodeRef>>,
    above: NodeRef,
    below: NodeRef,
    terminus: NodeRef,
    #[cfg(target_os = "android")]
    native: Option<gpui_android::NativeWindow>,
}

impl ComposeSurface {
    #[cfg(test)]
    pub(crate) fn for_tests(shared: Rc<Shared>) -> Self {
        Self {
            shared,
            window_nodes: RefCell::default(),
            above: NodeRef(ROOT_ABOVE),
            below: NodeRef(ROOT_BELOW),
            terminus: NodeRef(TERMINUS),
            #[cfg(target_os = "android")]
            native: None,
        }
    }

    fn tree(&self) -> std::cell::RefMut<'_, Tree> {
        self.shared.tree.borrow_mut()
    }

    /// A new control node of `kind` whose events route to `key`.
    pub(crate) fn control(&self, key: u64, kind: Kind) -> NodeRef {
        NodeRef(self.tree().mint(key, kind))
    }

    fn window_node(&self, key: u64, kind: Kind) -> NodeRef {
        if let Some(node) = self.window_nodes.borrow().get(&key) {
            return *node;
        }
        let mut tree = self.tree();
        let id = tree.mint(key, kind);
        tree.attach(ROOT_BELOW, id, <[u64]>::len);
        drop(tree);
        self.window_nodes.borrow_mut().insert(key, NodeRef(id));
        NodeRef(id)
    }
}

#[cfg(target_os = "android")]
struct ControlLayer {
    shared: Rc<Shared>,
    cx: gpui::AsyncWindowContext,
    native: Option<gpui_android::NativeWindow>,
}

#[cfg(target_os = "android")]
impl gpui_android::ControlLayer for ControlLayer {
    fn reattached(&self) {
        if let Ok(mut tree) = self.shared.tree.try_borrow_mut() {
            tree.resync();
        }
        // Props are written while painting: draw everything again.
        defer(&self.cx, |window, _| window.refresh());
    }

    fn take_batch(&self, out: &mut dyn FnMut(&[u8], usize)) {
        let Ok(mut tree) = self.shared.tree.try_borrow_mut() else {
            return;
        };
        if let Some(mirror) = self
            .native
            .as_ref()
            .and_then(|native| native.take_a11y_mirror())
        {
            use crate::platform::android::a11y;
            let entries = mirror
                .iter()
                .map(|node| a11y::entry(node.id, node.bounds, &node.node, node.focused))
                .collect();
            let items = a11y::interleave(entries, tree.control_frames());
            tree.write_a11y(&items);
        }
        if let Some((bytes, capacity)) = tree.take_batch() {
            out(bytes, capacity);
        }
    }

    fn deliver(&self, events: &[u8]) {
        self.shared.deliver(events, &mut |handler, value, held| {
            let shared = self.shared.clone();
            let async_cx = self.cx.clone();
            defer(&self.cx, move |window, cx| {
                handler(value, window, cx);
                if let Some(held) = held {
                    release_soon(shared, async_cx, held);
                }
            });
        });
    }
}

/// Releases `held` now, or a turn later if the tree is in use.
#[cfg(target_os = "android")]
fn release_soon(shared: Rc<Shared>, cx: gpui::AsyncWindowContext, held: Held) {
    if !shared.release(held) {
        let again = cx.clone();
        defer(&cx, move |_, _| release_soon(shared, again, held));
    }
}

/// Deferred a turn: Kotlin calls back from input dispatch, and GPUI must not be re-entered from
/// inside a JNI call.
#[cfg(target_os = "android")]
pub(crate) fn defer(
    cx: &gpui::AsyncWindowContext,
    run: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    cx.spawn(async move |cx| {
        let _ = cx.update(run);
    })
    .detach();
}

impl Surface for ComposeSurface {
    type View = NodeRef;
    type Sender = NativeEvent;

    #[cfg(target_os = "android")]
    fn new(window: &mut Window, cx: &mut App, dispatch: Rc<Dispatch<NativeEvent>>) -> Self {
        let handle = window.window_handle();
        let shared = Rc::new(Shared::new(
            handle.window_id().as_u64() as u32,
            Rc::downgrade(&dispatch),
        ));
        let native = gpui_android::NativeWindow::for_window(handle);
        if let Some(native) = &native {
            native.set_control_layer(Some(Rc::new(ControlLayer {
                shared: shared.clone(),
                cx: window.to_async(cx),
                native: Some(native.clone()),
            })));
        }
        Self {
            shared,
            window_nodes: RefCell::default(),
            above: NodeRef(ROOT_ABOVE),
            below: NodeRef(ROOT_BELOW),
            terminus: NodeRef(TERMINUS),
            native,
        }
    }

    #[cfg(not(target_os = "android"))]
    fn new(_: &mut Window, _: &mut App, _: Rc<Dispatch<NativeEvent>>) -> Self {
        unreachable!("tests build hosts from `ComposeSurface::for_tests`")
    }

    fn release(&self) {
        self.window_nodes.borrow_mut().clear();
        self.tree().clear();
        #[cfg(target_os = "android")]
        if let Some(native) = &self.native {
            native.set_control_layer(None);
        }
    }

    fn reader(kind: ValueKind) -> NativeRead {
        reader(kind)
    }

    fn layer(&self, layer: Layer) -> &NodeRef {
        match layer {
            Layer::Above => &self.above,
            Layer::Below => &self.below,
        }
    }

    fn terminus(&self) -> &NodeRef {
        &self.terminus
    }

    fn clip(&self, frame: Bounds<Pixels>) -> NodeRef {
        NodeRef(self.tree().clip(frame))
    }

    fn same(a: &NodeRef, b: &NodeRef) -> bool {
        a == b
    }

    fn add(&self, parent: &NodeRef, child: &NodeRef) {
        self.tree().attach(parent.0, child.0, <[u64]>::len);
    }

    fn insert(&self, parent: &NodeRef, child: &NodeRef, edge: Edge, sibling: Option<&NodeRef>) {
        let child_id = child.0;
        let sibling = sibling.map(|sibling| sibling.0);
        self.tree().attach(parent.0, child_id, |children| {
            let position = |id: u64| {
                children
                    .iter()
                    .filter(|other| **other != child_id)
                    .position(|other| *other == id)
            };
            match (edge, sibling.and_then(position)) {
                (Edge::Above, Some(at)) => at + 1,
                (Edge::Below, Some(at)) => at,
                (Edge::Above, None) => usize::MAX,
                (Edge::Below, None) => 0,
            }
        });
    }

    fn remove(&self, view: &NodeRef) {
        self.tree().remove(view.0);
    }

    fn set_frame(&self, view: &NodeRef, frame: Bounds<Pixels>) {
        self.tree().set_frame(view.0, frame);
    }

    fn set_hidden(&self, view: &NodeRef, hidden: bool) {
        self.tree().set_hidden(view.0, hidden);
    }

    fn set_alpha(&self, view: &NodeRef, alpha: f32) {
        self.tree().set_alpha(view.0, alpha);
    }

    fn link_focus(&self, from: &NodeRef, to: Option<&NodeRef>) {
        let to = to.map(|to| to.0).filter(|to| *to != TERMINUS);
        self.tree().link_focus(from.0, to);
    }
}

pub type NativeHost = Host<ComposeSurface>;

/// A slot's typed claim: a slot whose element type changes is rebuilt, as on the other platforms.
struct Placed<M>(NodeRef, PhantomData<fn() -> M>);

impl<M> Clone for Placed<M> {
    fn clone(&self) -> Self {
        Self(self.0, PhantomData)
    }
}

thread_local! {
    /// Set by [`NativeHost::within`]: the node controls are placed under, and where its top left
    /// is in the window.
    static PARENT: Cell<Option<(NodeRef, Point<Pixels>)>> = const { Cell::new(None) };
    /// Set by [`occluding`]: where controls placed now may show, the rest of the window being
    /// covered by something GPUI draws over them.
    static VISIBLE: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

/// Runs `paint` with every control it places cut to `visible`, as a modal sheet over the page
/// covers the page's controls below its top edge.
pub(crate) fn occluding<R>(visible: Option<Bounds<Pixels>>, paint: impl FnOnce() -> R) -> R {
    let previous = VISIBLE.replace(visible);
    let result = paint();
    VISIBLE.set(previous);
    result
}

impl NativeHost {
    /// The control at `key` this frame: a `kind` node in a clip at `bounds` cut by `mask`, made
    /// on first use. `M` is the element type, so a key reused by another element rebuilds.
    /// Inside [`Self::within`] it goes under that node instead, whole and relative to it.
    pub(crate) fn place<M: 'static>(
        &self,
        key: u64,
        kind: Kind,
        layer: Layer,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
    ) -> NodeRef {
        let (parent, bounds, mask) = match PARENT.get() {
            Some((parent, origin)) => {
                let local = Bounds::new(bounds.origin - origin, bounds.size);
                (Some(parent), local, local)
            }
            None => (
                None,
                bounds,
                VISIBLE
                    .get()
                    .map_or(mask, |visible| mask.intersect(&visible)),
            ),
        };
        self.place_in::<M>(key, kind, layer, parent, bounds, mask)
    }

    /// A node under `parent` that Kotlin lays out itself, such as a form's section or row.
    pub(crate) fn place_child<M: 'static>(&self, key: u64, kind: Kind, parent: NodeRef) -> NodeRef {
        let unit = Bounds::new(Point::default(), size(px(1.), px(1.)));
        self.place_in::<M>(key, kind, Layer::Above, Some(parent), unit, unit)
    }

    /// Places every control `paint` hosts under `parent`, its frame relative to `origin` (in
    /// window coordinates): a list row's control moves with the row Kotlin lays out.
    pub(crate) fn within<R>(
        parent: NodeRef,
        origin: Point<Pixels>,
        paint: impl FnOnce() -> R,
    ) -> R {
        let previous = PARENT.replace(Some((parent, origin)));
        let result = paint();
        PARENT.set(previous);
        result
    }

    fn place_in<M: 'static>(
        &self,
        key: u64,
        kind: Kind,
        layer: Layer,
        parent: Option<NodeRef>,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
    ) -> NodeRef {
        let placed = self.claim(key, layer, parent.as_ref(), bounds, mask, |surface| {
            let node = surface.control(key, kind);
            (Placed::<M>(node, PhantomData), node)
        });
        self.record(key);
        placed.0
    }

    /// The window's own node of `kind` for `key`, made on first use and kept until the window
    /// closes: no frame claims or retires it. Its events route to `key ^ channel` like a slot's.
    pub(crate) fn window_node(&self, key: u64, kind: Kind) -> NodeRef {
        self.inspect(|surface, _| surface.window_node(key, kind))
    }

    /// Writes `node`'s props that changed since Kotlin last saw them.
    pub(crate) fn props(&self, node: NodeRef, write: impl FnOnce(&mut Props<'_>)) {
        self.inspect(|surface, _| surface.tree().props(node.0, write));
    }

    /// A GPUI scroll area this frame: a drag that starts on a control inside it and moves along
    /// one of its axes is GPUI's once it passes the touch slop (design 1.4).
    pub(crate) fn scroll_region(&self, region: ScrollRegion) {
        self.inspect(|surface, _| surface.tree().scroll_region(region));
    }

    /// Ends the frame after [`Host::commit`]: stacking and scroll regions go into the batch.
    pub(crate) fn finish_frame(&self) {
        self.inspect(|surface, _| surface.tree().finish_frame());
    }
}

pub type Slot<'a> = crate::core::element::Slot<'a, NativeHost>;

impl Slot<'_> {
    /// [`NativeHost::place`] at this slot, above GPUI's content.
    pub(crate) fn place<M: 'static>(&self, kind: Kind) -> NodeRef {
        self.host
            .place::<M>(self.key, kind, Layer::Above, self.bounds, self.mask)
    }
}

#[cfg(target_os = "android")]
thread_local! {
    static MEASURED: RefCell<MeasureCache<(Kind, u64)>> = RefCell::new(MeasureCache::new());
}

/// A control's fitting size in dp from Kotlin's `Metrics`, cached per kind and props under the
/// current density, font scale and text key ([`MeasureCache`]). `props` are the encoded inputs
/// its size depends on (empty for fixed-size controls). Until an activity can answer, `fallback` stands in and nothing is cached.
pub(crate) fn measured(window: &Window, kind: Kind, props: &[u8], fallback: (f32, f32)) -> Style {
    let (width, height) = measure(window, kind, props).unwrap_or(fallback);
    Style {
        size: size(px(width).into(), px(height).into()),
        ..Default::default()
    }
}

#[cfg(target_os = "android")]
pub(crate) fn measure(window: &Window, kind: Kind, props: &[u8]) -> Option<(f32, f32)> {
    let native = gpui_android::NativeWindow::for_window(window.window_handle())?;
    let env = (
        native.density()?.to_bits(),
        native.font_scale()?.to_bits(),
        crate::platform::android::system::tokens::text_key(),
    );
    let mut hasher = DefaultHasher::new();
    props.hash(&mut hasher);
    let key = (kind, hasher.finish());
    if let Some(size) = MEASURED.with_borrow_mut(|cache| cache.get(env, key)) {
        return Some(size);
    }
    let size = native.measure(kind as u16, props)?;
    MEASURED.with_borrow_mut(|cache| cache.insert(key, size));
    Some(size)
}

#[cfg(not(target_os = "android"))]
pub(crate) fn measure(_: &Window, _: Kind, _: &[u8]) -> Option<(f32, f32)> {
    None
}
