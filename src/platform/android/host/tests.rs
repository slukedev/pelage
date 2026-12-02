use std::rc::Rc;

use gpui::{Bounds, Pixels, bounds, point, px, size};

use super::*;
use crate::core::host::Dispatch;
use crate::platform::android::batch::{EVENT_MAGIC, EventKind, PROTOCOL_VERSION};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    bounds(point(px(x), px(y)), size(px(w), px(h)))
}

const SCREEN: (f32, f32) = (400., 800.);

fn screen() -> Bounds<Pixels> {
    rect(0., 0., SCREEN.0, SCREEN.1)
}

struct Fixture {
    host: NativeHost,
    shared: Rc<Shared>,
    dispatch: Rc<Dispatch<NativeEvent>>,
}

fn fixture() -> Fixture {
    let dispatch = Rc::new(Dispatch::default());
    let shared = Rc::new(Shared::new(7, Rc::downgrade(&dispatch)));
    let host =
        NativeHost::from_surface(ComposeSurface::for_tests(shared.clone()), dispatch.clone());
    Fixture {
        host,
        shared,
        dispatch,
    }
}

impl Fixture {
    fn switch(&self, key: u64, at: Bounds<Pixels>, on: bool) -> NodeRef {
        let node = self
            .host
            .place::<()>(key, Kind::Switch, Layer::Above, at, screen());
        self.host.props(node, |props| {
            props.bool(Prop::On, on).bool(Prop::Enabled, true);
        });
        node
    }

    fn end(&self) -> Vec<String> {
        self.host.commit();
        self.host.finish_frame();
        self.take()
    }

    fn take(&self) -> Vec<String> {
        let mut tree = self.shared.tree.borrow_mut();
        tree.take_batch()
            .map(|(bytes, _)| ops(bytes))
            .unwrap_or_default()
    }
}

/// The batch's ops as lines; a test reads a whole frame at once.
fn ops(bytes: &[u8]) -> Vec<String> {
    let mut at = 24;
    let count = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let u8_ = |at: &mut usize| {
        *at += 1;
        bytes[*at - 1]
    };
    let u16_ = |at: &mut usize| {
        *at += 2;
        u16::from_le_bytes(bytes[*at - 2..*at].try_into().unwrap())
    };
    let u32_ = |at: &mut usize| {
        *at += 4;
        u32::from_le_bytes(bytes[*at - 4..*at].try_into().unwrap())
    };
    let u64_ = |at: &mut usize| {
        *at += 8;
        u64::from_le_bytes(bytes[*at - 8..*at].try_into().unwrap())
    };
    let f32_ = |at: &mut usize| f32::from_bits(u32_(at));
    let rect_ = |at: &mut usize| {
        let (x, y, w, h) = (f32_(at), f32_(at), f32_(at), f32_(at));
        format!("{x},{y} {w}x{h}")
    };
    let mut out = Vec::new();
    for _ in 0..count {
        let line = match u8_(&mut at) {
            0x01 => {
                let id = u64_(&mut at);
                let _instance = u32_(&mut at);
                let kind = u16_(&mut at);
                let layer = u8_(&mut at);
                let parent = u64_(&mut at);
                format!("node {id} kind={kind} layer={layer} parent={parent}")
            }
            0x02 => format!("remove {}", u64_(&mut at)),
            0x03 => {
                let id = u64_(&mut at);
                format!("frame {id} {}", rect_(&mut at))
            }
            0x04 => {
                let id = u64_(&mut at);
                format!("hidden {id} {}", u8_(&mut at))
            }
            0x05 => {
                let id = u64_(&mut at);
                format!("alpha {id} {}", f32_(&mut at))
            }
            0x06 => {
                let id = u64_(&mut at);
                let n = u32_(&mut at);
                let mut props = Vec::new();
                for _ in 0..n {
                    let prop = u16_(&mut at);
                    match u8_(&mut at) {
                        0 => props.push(format!("{prop}={}", u8_(&mut at) == 1)),
                        5 => {
                            let len = u32_(&mut at) as usize;
                            let text = std::str::from_utf8(&bytes[at..at + len]).unwrap();
                            at += len;
                            props.push(format!("{prop}={text:?}"));
                        }
                        9 => props.push(format!("{prop}=null")),
                        ty => panic!("prop type {ty} not parsed here"),
                    }
                }
                format!("props {id} {}", props.join(" "))
            }
            0x07 => {
                let n = u32_(&mut at);
                let entries: Vec<String> = (0..n)
                    .map(|_| {
                        let id = u64_(&mut at);
                        format!("{id}@{}", f32_(&mut at))
                    })
                    .collect();
                format!("z {}", entries.join(" "))
            }
            0x08 => {
                let from = u64_(&mut at);
                format!("focus {from} -> {}", u64_(&mut at))
            }
            0x09 => {
                let n = u32_(&mut at);
                let regions: Vec<String> = (0..n)
                    .map(|_| {
                        let r = rect_(&mut at);
                        format!("{r} axes={}", u8_(&mut at))
                    })
                    .collect();
                format!("scroll [{}]", regions.join(", "))
            }
            0x0C => {
                let id = u64_(&mut at);
                format!("parent {id} -> {}", u64_(&mut at))
            }
            op => panic!("op {op:#x} not parsed here"),
        };
        out.push(line);
    }
    assert_eq!(at, bytes.len(), "trailing bytes after {out:?}");
    out
}

fn bool_events(events: &[(u64, u32, bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&EVENT_MAGIC.to_le_bytes());
    out.extend_from_slice(&PROTOCOL_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(events.len() as u32).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for (node, instance, on) in events {
        out.push(EventKind::Bool as u8);
        out.extend_from_slice(&node.to_le_bytes());
        out.extend_from_slice(&instance.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.push(u8::from(*on));
    }
    out
}

fn instance(fixture: &Fixture, node: NodeRef) -> u32 {
    fixture.shared.tree.borrow().instance_of(node.0).unwrap()
}

#[test]
fn a_new_control_is_announced_in_its_clip_with_frames_props_and_stacking() {
    let f = fixture();
    let switch = f.switch(1, rect(300., 100., 52., 48.), true);
    let clip = switch.0 - 1;
    assert_eq!(
        f.end(),
        [
            format!("node {clip} kind=1 layer=0 parent=0"),
            format!("frame {clip} 300,100 52x48"),
            format!("node {} kind=5 layer=0 parent={clip}", switch.0),
            format!("frame {} 0,0 52x48", switch.0),
            format!("props {} 12=true 1=true", switch.0),
            format!("focus {} -> 0", switch.0),
            format!("z {}@0 {clip}@0", switch.0),
        ]
    );
}

#[test]
fn a_steady_frame_hands_kotlin_nothing() {
    let f = fixture();
    f.switch(1, rect(300., 100., 52., 48.), false);
    f.end();
    f.switch(1, rect(300., 100., 52., 48.), false);
    assert!(f.end().is_empty());
}

#[test]
fn a_control_that_only_moved_writes_only_its_clip_frame() {
    let f = fixture();
    let switch = f.switch(1, rect(300., 100., 52., 48.), false);
    f.end();
    f.switch(1, rect(300., 60.5, 52., 48.), false);
    assert_eq!(f.end(), [format!("frame {} 300,60.5 52x48", switch.0 - 1)]);
}

#[test]
fn a_control_scrolled_partly_out_keeps_its_place_inside_a_smaller_clip() {
    let f = fixture();
    let switch = f.switch(1, rect(300., 100., 52., 48.), false);
    f.end();
    f.host.place::<()>(
        1,
        Kind::Switch,
        Layer::Above,
        rect(300., -20., 52., 48.),
        screen(),
    );
    assert_eq!(
        f.end(),
        [
            format!("frame {} 300,0 52x28", switch.0 - 1),
            format!("frame {} 0,-20 52x48", switch.0),
        ]
    );
}

#[test]
fn a_control_not_painted_this_frame_is_removed_with_its_clip() {
    let f = fixture();
    let first = f.switch(1, rect(0., 0., 52., 48.), false);
    f.switch(2, rect(0., 60., 52., 48.), false);
    f.end();
    f.switch(2, rect(0., 60., 52., 48.), false);
    let lines = f.end();
    assert_eq!(lines[0], format!("remove {}", first.0 - 1));
    assert!(f.shared.tree.borrow().instance_of(first.0).is_none());
}

#[test]
fn props_write_only_what_changed_and_null_resets_once() {
    let f = fixture();
    let switch = f.switch(1, rect(0., 0., 52., 48.), false);
    f.host.props(switch, |props| {
        props.opt(Prop::AccessibilityLabel, Some("Wi-Fi"), |p, prop, v| {
            p.str(prop, v)
        });
    });
    f.end();
    f.switch(1, rect(0., 0., 52., 48.), true);
    f.host.props(switch, |props| {
        props.opt::<&str>(Prop::AccessibilityLabel, None, |p, prop, v| p.str(prop, v));
    });
    assert_eq!(
        f.end(),
        [
            format!("props {} 12=true", switch.0),
            format!("props {} 2=null", switch.0),
        ]
    );
    f.switch(1, rect(0., 0., 52., 48.), true);
    f.host.props(switch, |props| {
        props.opt::<&str>(Prop::AccessibilityLabel, None, |p, prop, v| p.str(prop, v));
    });
    assert!(f.end().is_empty());
}

#[test]
fn a_toggle_reaches_the_handler_and_a_refused_one_is_turned_back() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.host
        .on_change(42, ValueKind::Bool, Some(Rc::new(|_, _, _| {})));
    f.end();

    let mut values = Vec::new();
    let mut holds = Vec::new();
    f.shared.deliver(
        &bool_events(&[(switch.0, instance(&f, switch), true)]),
        &mut |_, value, held| {
            values.push(*value.downcast::<NativeValue>().unwrap());
            holds.extend(held);
        },
    );
    assert_eq!(values, [NativeValue::Bool(true)]);
    for held in holds {
        assert!(f.shared.release(held));
    }

    // The app kept it off: Kotlin shows on, so the next frame sends off again.
    f.switch(42, rect(0., 0., 52., 48.), false);
    assert_eq!(f.end(), [format!("props {} 12=false", switch.0)]);
}

#[test]
fn a_frame_before_the_handler_ran_leaves_the_change_kotlin_shows() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.host
        .on_change(42, ValueKind::Bool, Some(Rc::new(|_, _, _| {})));
    f.end();

    let mut holds = Vec::new();
    f.shared.deliver(
        &bool_events(&[(switch.0, instance(&f, switch), true)]),
        &mut |_, _, held| holds.extend(held),
    );
    assert_eq!(holds.len(), 1);

    // The deferred handler has not run, so the app still says off: nothing goes back.
    f.switch(42, rect(0., 0., 52., 48.), false);
    assert!(f.end().is_empty());

    // Once it ran and took the change, the frame agrees with Kotlin and writes nothing.
    assert!(f.shared.release(holds[0]));
    f.switch(42, rect(0., 0., 52., 48.), true);
    assert!(f.end().is_empty());
}

#[test]
fn a_change_without_a_handler_holds_nothing() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.end();
    let mut holds = Vec::new();
    f.shared.deliver(
        &bool_events(&[(switch.0, instance(&f, switch), true)]),
        &mut |_, _, held| holds.extend(held),
    );
    assert!(holds.is_empty());
    f.switch(42, rect(0., 0., 52., 48.), false);
    assert_eq!(f.end(), [format!("props {} 12=false", switch.0)]);
}

#[test]
fn an_accepted_toggle_writes_nothing_back() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.end();
    f.shared.deliver(
        &bool_events(&[(switch.0, instance(&f, switch), true)]),
        &mut |_, _, _| {},
    );
    f.switch(42, rect(0., 0., 52., 48.), true);
    assert!(f.end().is_empty());
}

#[test]
fn events_for_rebuilt_or_removed_controls_are_dropped() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.host
        .on_change(42, ValueKind::Bool, Some(Rc::new(|_, _, _| {})));
    f.end();
    let stale = instance(&f, switch).wrapping_add(1);
    let mut delivered = 0;
    f.shared.deliver(
        &bool_events(&[(switch.0, stale, true), (9999, 1, true)]),
        &mut |_, _, _| delivered += 1,
    );
    assert_eq!(delivered, 0);
}

#[test]
fn a_malformed_event_buffer_delivers_nothing() {
    let f = fixture();
    let switch = f.switch(42, rect(0., 0., 52., 48.), false);
    f.host
        .on_change(42, ValueKind::Bool, Some(Rc::new(|_, _, _| {})));
    f.end();
    let mut bytes = bool_events(&[(switch.0, instance(&f, switch), true)]);
    bytes.push(0);
    let mut delivered = 0;
    f.shared.deliver(&bytes, &mut |_, _, _| delivered += 1);
    assert_eq!(delivered, 0);
    assert!(f.dispatch.route(42).is_some());
}

#[test]
fn scroll_regions_are_sent_when_they_change() {
    let f = fixture();
    let region = ScrollRegion {
        bounds: rect(0., 80., 400., 720.),
        horizontal: false,
        vertical: true,
    };
    f.host.scroll_region(region);
    assert_eq!(f.end(), ["scroll [0,80 400x720 axes=2]"]);
    f.host.scroll_region(region);
    assert!(f.end().is_empty());
    assert_eq!(f.end(), ["scroll []"]);
}

#[test]
fn a_batch_is_handed_over_once() {
    let f = fixture();
    f.switch(1, rect(0., 0., 52., 48.), false);
    f.host.commit();
    f.host.finish_frame();
    assert!(!f.take().is_empty());
    assert!(f.take().is_empty());
}

#[test]
fn values_convert_to_the_kind_a_handler_reads() {
    let event = NativeEvent {
        node: 1,
        channel: 0,
        payload: EventPayload::Bool(true),
    };
    assert_eq!(event.value(ValueKind::Bool), NativeValue::Bool(true));
    assert_eq!(event.value(ValueKind::Int), NativeValue::Int(1));
    assert_eq!(event.value(ValueKind::None), NativeValue::None);
}

#[test]
fn a_new_activity_gets_every_node_again_and_the_next_frame_rewrites_props() {
    let f = fixture();
    let switch = f.switch(1, rect(300., 100., 52., 48.), true);
    let clip = switch.0 - 1;
    f.end();
    f.shared.tree.borrow_mut().resync();
    f.host.finish_frame();
    let ops = f.take();
    assert_eq!(
        &ops[..4],
        [
            format!("node {clip} kind=1 layer=0 parent=0"),
            format!("frame {clip} 300,100 52x48"),
            format!("node {} kind=5 layer=0 parent={clip}", switch.0),
            format!("frame {} 0,0 52x48", switch.0),
        ]
    );
    assert!(ops[4].starts_with("z "), "{ops:?}");
    f.switch(1, rect(300., 100., 52., 48.), true);
    assert_eq!(f.end(), [format!("props {} 12=true 1=true", switch.0)]);
}

#[test]
fn a_hidden_control_stays_hidden_after_a_resync() {
    let f = fixture();
    let switch = f.switch(1, rect(300., -100., 52., 48.), true);
    f.end();
    f.shared.tree.borrow_mut().resync();
    let ops = f.take();
    assert!(
        ops.contains(&format!("hidden {} 1", switch.0 - 1)),
        "{ops:?}"
    );
}

#[test]
fn within_a_row_a_control_goes_under_it_relative_to_its_origin() {
    let f = fixture();
    let form = f
        .host
        .place::<()>(9, Kind::Form, Layer::Above, screen(), screen());
    let row = f.host.place_child::<u8>(10, Kind::FormRow, form);
    let switch = NativeHost::within(row, point(px(16.), px(200.)), || {
        f.switch(11, rect(316., 210., 52., 48.), true)
    });
    let ops = f.end();
    let clip = switch.0 - 1;
    assert!(
        ops.contains(&format!("parent {clip} -> {}", row.0)),
        "{ops:?}"
    );
    assert!(
        ops.contains(&format!("frame {clip} 300,10 52x48")),
        "{ops:?}"
    );
}
