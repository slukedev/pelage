use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{App, Bounds, EntityId, Pixels, Window, point, px, size};

use super::{Dispatch, Edge, Host, Read, Surface, anchor};
use crate::core::value::{Layer, NativeValue, ValueKind};

const ABOVE: u32 = 1;
const BELOW: u32 = 2;
const TERMINUS: u32 = 3;

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Add(u32, u32),
    Insert(u32, u32, Edge, Option<u32>),
    Remove(u32),
    Frame(u32, Bounds<Pixels>),
    Hidden(u32, bool),
    Alpha(u32, f32),
    Link(u32, Option<u32>),
}

/// Records every call and keeps the tree and focus chain a real platform would end up with.
struct Fake {
    next_id: Cell<u32>,
    ops: RefCell<Vec<Op>>,
    children: RefCell<HashMap<u32, Vec<u32>>>,
    focus: RefCell<HashMap<u32, Option<u32>>>,
    views: [u32; 3],
}

impl Fake {
    fn mint(&self) -> u32 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    fn detach(&self, view: u32) {
        for children in self.children.borrow_mut().values_mut() {
            children.retain(|child| *child != view);
        }
    }
}

impl Surface for Fake {
    type View = u32;
    type Sender = ();

    fn new(_: &mut Window, _: &mut App, _: Rc<Dispatch<()>>) -> Self {
        unreachable!("tests build hosts with `Host::from_surface`")
    }

    fn release(&self) {}

    fn reader(_: ValueKind) -> Read<()> {
        Rc::new(|_| Box::new(NativeValue::None))
    }

    fn layer(&self, layer: Layer) -> &u32 {
        match layer {
            Layer::Above => &self.views[0],
            Layer::Below => &self.views[1],
        }
    }

    fn terminus(&self) -> &u32 {
        &self.views[2]
    }

    fn clip(&self, _: Bounds<Pixels>) -> u32 {
        self.mint()
    }

    fn same(a: &u32, b: &u32) -> bool {
        a == b
    }

    fn add(&self, parent: &u32, child: &u32) {
        self.ops.borrow_mut().push(Op::Add(*parent, *child));
        self.detach(*child);
        self.children
            .borrow_mut()
            .entry(*parent)
            .or_default()
            .push(*child);
    }

    fn insert(&self, parent: &u32, child: &u32, edge: Edge, sibling: Option<&u32>) {
        let sibling = sibling.copied();
        self.ops
            .borrow_mut()
            .push(Op::Insert(*parent, *child, edge, sibling));
        self.detach(*child);
        let mut tree = self.children.borrow_mut();
        let list = tree.entry(*parent).or_default();
        let at = match (sibling, edge) {
            (Some(sibling), edge) => {
                let at = list.iter().position(|v| *v == sibling).unwrap();
                at + usize::from(edge == Edge::Above)
            }
            (None, Edge::Above) => list.len(),
            (None, Edge::Below) => 0,
        };
        list.insert(at, *child);
    }

    fn remove(&self, view: &u32) {
        self.ops.borrow_mut().push(Op::Remove(*view));
        self.detach(*view);
    }

    fn set_frame(&self, view: &u32, frame: Bounds<Pixels>) {
        self.ops.borrow_mut().push(Op::Frame(*view, frame));
    }

    fn set_hidden(&self, view: &u32, hidden: bool) {
        self.ops.borrow_mut().push(Op::Hidden(*view, hidden));
    }

    fn set_alpha(&self, view: &u32, alpha: f32) {
        self.ops.borrow_mut().push(Op::Alpha(*view, alpha));
    }

    fn link_focus(&self, from: &u32, to: Option<&u32>) {
        self.ops.borrow_mut().push(Op::Link(*from, to.copied()));
        self.focus.borrow_mut().insert(*from, to.copied());
    }
}

/// A view made for a key: `(key, view id)`, so tests can tell a rebuilt view from a reused one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Made(u64, u32);

struct Rig {
    host: Host<Fake>,
    made: Rc<Cell<usize>>,
}

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

fn window() -> Bounds<Pixels> {
    bounds(0., 0., 1000., 1000.)
}

impl Rig {
    fn new() -> Self {
        let fake = Fake {
            next_id: Cell::new(100),
            ops: RefCell::default(),
            children: RefCell::default(),
            focus: RefCell::default(),
            views: [ABOVE, BELOW, TERMINUS],
        };
        Self {
            host: Host::from_surface(fake, Rc::new(Dispatch::default())),
            made: Rc::default(),
        }
    }

    fn place(&self, key: u64) -> Made {
        self.place_at(key, bounds(key as f32, 0., 10., 10.), window())
    }

    fn place_at(&self, key: u64, at: Bounds<Pixels>, mask: Bounds<Pixels>) -> Made {
        let made = self.made.clone();
        let view = self.host.claim(key, Layer::Above, None, at, mask, |fake| {
            made.set(made.get() + 1);
            let id = fake.mint();
            (Made(key, id), id)
        });
        self.host.record(key);
        view
    }

    fn frame(&self, keys: &[u64]) -> Vec<Op> {
        for key in keys {
            self.place(*key);
        }
        self.commit()
    }

    fn commit(&self) -> Vec<Op> {
        self.take_ops();
        self.host.commit();
        self.take_ops()
    }

    fn take_ops(&self) -> Vec<Op> {
        self.host
            .inspect(|fake, _| std::mem::take(&mut *fake.ops.borrow_mut()))
    }

    fn clip(&self, key: u64) -> u32 {
        let view = self.view(key);
        self.host.inspect(|fake, _| {
            fake.children
                .borrow()
                .iter()
                .find_map(|(parent, children)| children.contains(&view).then_some(*parent))
                .unwrap()
        })
    }

    fn view(&self, key: u64) -> u32 {
        self.host.inspect(|_, slots| {
            let id = slots
                .0
                .get(&key)
                .unwrap_or_else(|| panic!("{key} is not hosted"));
            id.view
        })
    }

    /// Keys stacked bottom to top in the Above layer.
    fn stack(&self) -> Vec<u64> {
        self.host.inspect(|fake, slots| {
            fake.children.borrow()[&ABOVE]
                .iter()
                .map(|clip| slots.by_clip(clip).unwrap())
                .collect()
        })
    }

    /// Keys in focus order, walked from the terminus back to it.
    fn focus_chain(&self) -> Vec<u64> {
        self.host.inspect(|fake, slots| {
            let focus = fake.focus.borrow();
            let mut chain = Vec::new();
            let mut at = focus.get(&TERMINUS).copied().flatten();
            while let Some(view) = at.filter(|view| *view != TERMINUS) {
                chain.push(slots.by_view(&view).unwrap());
                assert!(
                    chain.len() <= slots.len(),
                    "focus loops without the terminus"
                );
                at = focus.get(&view).copied().flatten();
            }
            chain
        })
    }

    fn listen(&self, owner: u64, tag: u64) {
        let handler = Rc::new(|_: Box<dyn std::any::Any>, _: &mut Window, _: &mut App| {});
        self.host
            .on_event_channel(owner, tag, Fake::reader(ValueKind::None), Some(handler));
    }

    fn routes(&self, tag: u64) -> bool {
        self.host.0.borrow().dispatch.route(tag).is_some()
    }
}

#[test]
fn a_view_painted_every_frame_is_made_once() {
    let rig = Rig::new();
    let first = rig.place(1);
    rig.commit();
    let second = rig.place(1);
    rig.commit();
    assert_eq!(first, second);
    assert_eq!(rig.made.get(), 1);
    assert_eq!(rig.host.len(), 1);
}

#[test]
fn a_view_not_painted_for_a_frame_is_retired_with_its_clip() {
    let rig = Rig::new();
    rig.frame(&[1, 2]);
    let gone = rig.clip(2);
    let ops = rig.frame(&[1]);
    assert!(ops.contains(&Op::Remove(gone)));
    assert_eq!(rig.host.len(), 1);
    assert_eq!(rig.stack(), [1]);
}

#[test]
fn a_view_of_another_type_under_the_same_key_is_rebuilt() {
    let rig = Rig::new();
    rig.place(1);
    rig.commit();
    let old = rig.clip(1);
    rig.take_ops();
    let other: u8 = rig
        .host
        .claim(1, Layer::Above, None, window(), window(), |fake| {
            (7u8, fake.mint())
        });
    assert_eq!(other, 7);
    assert!(rig.take_ops().contains(&Op::Remove(old)));
    assert_ne!(rig.clip(1), old);
}

#[test]
fn a_view_moved_to_another_layer_is_rebuilt() {
    let rig = Rig::new();
    rig.frame(&[1]);
    rig.host
        .claim(1, Layer::Below, None, window(), window(), |fake| {
            (Made(1, 0), fake.mint())
        });
    rig.host.record(1);
    rig.commit();
    rig.host.inspect(|fake, _| {
        assert_eq!(fake.children.borrow()[&BELOW].len(), 1);
        assert!(fake.children.borrow()[&ABOVE].is_empty());
    });
}

#[test]
fn frames_hidden_and_alpha_are_written_only_when_they_change() {
    let rig = Rig::new();
    let at = bounds(10., 10., 50., 50.);
    rig.place_at(1, at, window());
    let view = rig.view(1);
    let clip = rig.clip(1);
    let ops = rig.take_ops();
    assert!(ops.contains(&Op::Frame(view, bounds(0., 0., 50., 50.))));
    assert!(
        !ops.iter()
            .any(|op| matches!(op, Op::Frame(v, _) if *v == clip))
    );
    rig.commit();

    rig.place_at(1, at, window());
    assert!(rig.take_ops().is_empty());
    rig.commit();

    let away = bounds(500., 0., 10., 10.);
    let visible = at.intersect(&away);
    rig.place_at(1, at, away);
    assert_eq!(
        rig.take_ops(),
        [
            Op::Frame(clip, visible),
            Op::Frame(view, at - visible.origin),
            Op::Hidden(clip, true),
        ]
    );
}

#[test]
fn alpha_set_while_painting_fades_the_clip() {
    let rig = Rig::new();
    rig.host.set_alpha(0.5);
    rig.place(1);
    let clip = rig.clip(1);
    assert!(rig.take_ops().contains(&Op::Alpha(clip, 0.5)));
}

#[test]
fn views_under_the_occluder_hide_until_it_lifts() {
    let rig = Rig::new();
    rig.host.set_occluder(Some(bounds(100., 100., 200., 200.)));
    rig.place_at(1, bounds(150., 150., 40., 20.), window());
    rig.place_at(2, bounds(600., 600., 40., 20.), window());
    rig.host.set_occluder(None);
    rig.place_at(3, bounds(150., 150., 40., 20.), window());
    let ops = rig.take_ops();
    assert!(ops.contains(&Op::Hidden(rig.clip(1), true)));
    assert!(
        !ops.iter()
            .any(|op| matches!(op, Op::Hidden(..)) && *op != Op::Hidden(rig.clip(1), true))
    );
    rig.commit();
    rig.place_at(1, bounds(150., 150., 40., 20.), window());
    assert!(rig.take_ops().contains(&Op::Hidden(rig.clip(1), false)));
}

#[test]
fn views_created_around_older_ones_stack_in_paint_order() {
    let order = [1, 2, 10, 11, 3, 4, 12];
    let new = |key: &u64| *key < 10;
    let mut stack: Vec<u64> = order.iter().copied().filter(|key| !new(key)).collect();
    stack.extend(order.iter().copied().filter(new));
    for (at, key) in order.iter().enumerate().filter(|(_, key)| new(key)) {
        if let Some((edge, neighbour)) = anchor(&order, at, |_| true, new) {
            stack.retain(|other| other != key);
            let to = stack.iter().position(|other| *other == neighbour).unwrap();
            stack.insert(to + usize::from(edge == Edge::Above), *key);
        }
    }
    assert_eq!(stack, order);
}

#[test]
fn a_mask_clear_of_the_bounds_leaves_an_empty_rect_not_a_negative_one() {
    let element = bounds(0., 0., 50., 50.);
    for mask in [
        bounds(0., 500., 50., 20.),
        bounds(500., 0., 20., 50.),
        bounds(50., 0., 50., 50.),
    ] {
        let visible = element.intersect(&mask);
        assert!(visible.is_empty());
        assert!(visible.size.width >= px(0.) && visible.size.height >= px(0.));
    }
}

#[test]
fn an_unchanged_frame_neither_restacks_nor_relinks() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    assert!(rig.frame(&[1, 2, 3]).is_empty());
}

#[test]
fn new_views_between_survivors_are_inserted_next_to_a_neighbour() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    let ops = rig.frame(&[5, 1, 4, 2, 3]);
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, Op::Insert(..)))
        .cloned()
        .collect();
    assert_eq!(
        inserts,
        [
            Op::Insert(ABOVE, rig.clip(5), Edge::Below, Some(rig.clip(1))),
            Op::Insert(ABOVE, rig.clip(4), Edge::Above, Some(rig.clip(1))),
        ]
    );
    assert_eq!(rig.stack(), [5, 1, 4, 2, 3]);
}

#[test]
fn reordered_survivors_restack_every_view() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    let ops = rig.frame(&[3, 1, 2]);
    let inserts: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, Op::Insert(..)))
        .cloned()
        .collect();
    let full: Vec<_> = [3, 1, 2]
        .into_iter()
        .map(|key| Op::Insert(ABOVE, rig.clip(key), Edge::Above, None))
        .collect();
    assert_eq!(inserts, full);
    assert_eq!(rig.stack(), [3, 1, 2]);
}

#[test]
fn a_retired_view_leaves_survivors_in_place() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    let ops = rig.frame(&[1, 3]);
    assert!(!ops.iter().any(|op| matches!(op, Op::Insert(..))));
    assert_eq!(rig.stack(), [1, 3]);
}

#[test]
fn focus_runs_from_the_terminus_through_paint_order_and_back() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    assert_eq!(rig.focus_chain(), [1, 2, 3]);
    let last = rig.view(3);
    rig.host
        .inspect(|fake, _| assert_eq!(fake.focus.borrow()[&last], Some(TERMINUS)));
}

#[test]
fn only_links_that_changed_are_rewritten() {
    let rig = Rig::new();
    rig.frame(&[1, 2, 3]);
    let ops = rig.frame(&[1, 3]);
    let links: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, Op::Link(..)))
        .cloned()
        .collect();
    assert_eq!(links, [Op::Link(rig.view(1), Some(rig.view(3)))]);
    assert_eq!(rig.focus_chain(), [1, 3]);
}

#[test]
fn links_touching_a_new_view_are_rewritten_even_if_the_keys_match() {
    let rig = Rig::new();
    rig.frame(&[1, 2]);
    rig.frame(&[1]);
    let ops = rig.frame(&[1, 2]);
    let links: Vec<_> = ops
        .iter()
        .filter(|op| matches!(op, Op::Link(..)))
        .cloned()
        .collect();
    assert_eq!(
        links,
        [
            Op::Link(rig.view(1), Some(rig.view(2))),
            Op::Link(rig.view(2), Some(TERMINUS)),
        ]
    );
    assert_eq!(rig.focus_chain(), [1, 2]);
}

#[test]
fn an_empty_frame_unlinks_the_terminus() {
    let rig = Rig::new();
    rig.frame(&[1]);
    let ops = rig.frame(&[]);
    assert!(ops.contains(&Op::Link(TERMINUS, None)));
    assert!(rig.host.is_empty());
}

#[test]
fn retiring_a_view_retires_every_channel_it_owns() {
    let rig = Rig::new();
    rig.place(1);
    rig.place(2);
    rig.listen(1, 1);
    rig.listen(1, 99);
    rig.listen(2, 2);
    rig.commit();
    rig.frame(&[2]);
    assert!(!rig.routes(1));
    assert!(!rig.routes(99));
    assert!(rig.routes(2));
}

#[test]
fn a_missing_handler_removes_the_route() {
    let rig = Rig::new();
    rig.place(1);
    rig.listen(1, 1);
    assert!(rig.routes(1));
    rig.host.on_change(1, ValueKind::Bool, None);
    assert!(!rig.routes(1));
}

#[test]
fn a_cached_view_replaying_its_paint_keeps_its_views() {
    let rig = Rig::new();
    let owner = EntityId::from(7u64);

    let from = rig.host.placed();
    rig.place(1);
    rig.place(2);
    rig.host.keep(owner, from, true);
    rig.commit();

    let from = rig.host.placed();
    rig.host.keep(owner, from, false);
    rig.commit();
    assert_eq!(rig.host.len(), 2);
    assert_eq!(rig.stack(), [1, 2]);

    rig.commit();
    assert!(rig.host.is_empty());
}

#[test]
fn a_cached_view_that_repaints_records_its_new_views() {
    let rig = Rig::new();
    let owner = EntityId::from(7u64);
    rig.host.keep(owner, rig.host.placed(), true);
    rig.commit();

    let from = rig.host.placed();
    rig.place(3);
    rig.host.keep(owner, from, false);
    rig.commit();

    let from = rig.host.placed();
    rig.host.keep(owner, from, false);
    rig.commit();
    assert_eq!(rig.stack(), [3]);
}

mod properties {
    use proptest::prelude::*;

    use super::*;

    /// Keys a multiple of three live in the Below layer, the rest Above.
    fn layer_of(key: u64) -> Layer {
        if key.is_multiple_of(3) {
            Layer::Below
        } else {
            Layer::Above
        }
    }

    fn frames() -> impl Strategy<Value = Vec<Vec<u64>>> {
        let keys: Vec<u64> = (1..=12).collect();
        let frame = prop::sample::subsequence(keys, 0..=12).prop_shuffle();
        prop::collection::vec(frame, 1..10)
    }

    impl Rig {
        fn paint(&self, keys: &[u64]) {
            for key in keys {
                let made = self.made.clone();
                let at = bounds(*key as f32, 0., 10., 10.);
                self.host
                    .claim(*key, layer_of(*key), None, at, window(), |fake| {
                        made.set(made.get() + 1);
                        let id = fake.mint();
                        (Made(*key, id), id)
                    });
                self.host.record(*key);
                self.listen(*key, *key);
            }
            self.commit();
        }

        fn layer_stack(&self, layer: u32) -> Vec<u64> {
            self.host.inspect(|fake, slots| {
                fake.children
                    .borrow()
                    .get(&layer)
                    .into_iter()
                    .flatten()
                    .map(|clip| slots.by_clip(clip).unwrap())
                    .collect()
            })
        }
    }

    proptest! {
        /// Whatever came before, every committed frame leaves each layer stacked and focus
        /// linked in paint order, holds exactly the painted views and routes only their events.
        #[test]
        fn every_frame_ends_stacked_and_linked_in_paint_order(frames in frames()) {
            let rig = Rig::new();
            for keys in &frames {
                rig.paint(keys);
                let in_layer = |layer: Layer| -> Vec<u64> {
                    keys.iter().copied().filter(|key| layer_of(*key) == layer).collect()
                };
                prop_assert_eq!(rig.layer_stack(ABOVE), in_layer(Layer::Above));
                prop_assert_eq!(rig.layer_stack(BELOW), in_layer(Layer::Below));
                prop_assert_eq!(&rig.focus_chain(), keys);
                prop_assert_eq!(rig.host.len(), keys.len());
                for key in 1..=12 {
                    prop_assert_eq!(rig.routes(key), keys.contains(&key));
                }
            }
        }

        /// A view painted in consecutive frames is the same view, never rebuilt.
        #[test]
        fn a_view_painted_in_consecutive_frames_is_made_once(frames in frames()) {
            let rig = Rig::new();
            let mut made = 0;
            let mut last: Vec<u64> = Vec::new();
            for keys in &frames {
                rig.paint(keys);
                made += keys.iter().filter(|key| !last.contains(key)).count();
                prop_assert_eq!(rig.made.get(), made);
                last.clone_from(keys);
            }
        }
    }
}

/// A surface that does nothing, so a measurement times only [`Host`].
struct Null([u32; 3], Cell<u32>);

impl Surface for Null {
    type View = u32;
    type Sender = ();

    fn new(_: &mut Window, _: &mut App, _: Rc<Dispatch<()>>) -> Self {
        unreachable!("built with `Host::from_surface`")
    }
    fn release(&self) {}
    fn reader(_: ValueKind) -> Read<()> {
        Rc::new(|_| Box::new(()))
    }
    fn layer(&self, _: Layer) -> &u32 {
        &self.0[0]
    }
    fn terminus(&self) -> &u32 {
        &self.0[2]
    }
    fn clip(&self, _: Bounds<Pixels>) -> u32 {
        self.1.set(self.1.get() + 1);
        self.1.get()
    }
    fn same(a: &u32, b: &u32) -> bool {
        a == b
    }
    fn add(&self, _: &u32, _: &u32) {}
    fn insert(&self, _: &u32, _: &u32, _: Edge, _: Option<&u32>) {}
    fn remove(&self, _: &u32) {}
    fn set_frame(&self, _: &u32, _: Bounds<Pixels>) {}
    fn set_hidden(&self, _: &u32, _: bool) {}
    fn set_alpha(&self, _: &u32, _: f32) {}
    fn link_focus(&self, _: &u32, _: Option<&u32>) {}
}

/// How long `Host::commit` takes for thousands of views: `cargo test --release --lib
/// thousands_of_views -- --ignored --nocapture`. Not timed in CI.
#[test]
#[ignore = "a measurement, not a check"]
fn thousands_of_views_commit_in_linear_time() {
    use std::time::Instant;

    for count in [2_000u64, 8_000, 32_000] {
        let host = Host::from_surface(Null([1, 2, 3], Cell::new(100)), Rc::default());
        let paint = |keys: &mut dyn Iterator<Item = u64>| {
            for key in keys {
                host.claim(key, Layer::Above, None, window(), window(), |null| {
                    ((), null.clip(window()))
                });
                host.record(key);
                host.on_event(
                    key,
                    Null::reader(ValueKind::None),
                    Some(Rc::new(|_, _, _| {})),
                );
            }
            let started = Instant::now();
            host.commit();
            started.elapsed()
        };
        let created = paint(&mut (1..=count));
        let reordered = paint(&mut (1..=count).rev());
        let retired = paint(&mut std::iter::empty());
        println!(
            "{count} views: commit {created:?} when created, {reordered:?} when reversed, \
             {retired:?} when retired"
        );
    }
}
