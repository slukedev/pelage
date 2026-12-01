//! `native_context_menu` as Android shows one: a long press on the region (or a secondary click,
//! or a tap for `opens_on_click`) opens a Material 3 Expressive menu at the touch point. GPUI
//! recognizes the press, so taps and scrolls inside the region stay GPUI's; the hosted node only
//! anchors the menu and carries its rows.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, LongPressEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TouchPhase,
    Window,
};

use crate::controls::NativeContextMenu;
use crate::core::value::{Layer, NativeDispatch, element_key};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};

/// Xored into the element's key: the channel its menu reports closing on.
const CLOSE: u64 = 1;

/// What the element keeps between frames: how many times it asked the menu to open, and where.
#[derive(Default)]
struct Opening {
    serial: Cell<i64>,
    at: Cell<Point<Pixels>>,
}

impl Opening {
    fn open(&self, at: Point<Pixels>, window: &mut Window) {
        self.serial.set(self.serial.get() + 1);
        self.at.set(at);
        window.refresh();
    }
}

fn event_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| Box::new(event.clone()) as Box<dyn Any>)
}

impl gpui::Element for NativeContextMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let Some(id) = id else {
            return;
        };
        let opening = window.with_element_state::<Rc<Opening>, _>(id, |held, _| {
            let held = held.unwrap_or_default();
            (held.clone(), held)
        });
        listen(&opening, bounds, self.on_click, window);

        let entries = match &self.build {
            Some(build) => build(bounds.origin, window, cx),
            None => std::mem::take(&mut self.entries),
        };
        let key = element_key(Some(id));
        let host = NativeHost::get(window, cx);
        let mask = window.content_mask().bounds;
        let node = host.place::<Self>(key, Kind::ContextMenu, Layer::Above, bounds, mask);
        let at = opening.at.get();
        host.props(node, |props| {
            props
                .menu(Prop::Menu, &entries, &material_name)
                .i64(Prop::OpenSerial, opening.serial.get())
                .f64_range(
                    Prop::Anchor,
                    f64::from(f32::from(at.x)),
                    f64::from(f32::from(at.y)),
                );
        });

        let picked = self.on_select.take().map(|handler| -> NativeDispatch {
            Rc::new(move |value, window, cx| {
                let Ok(event) = value.downcast::<NativeEvent>() else {
                    return;
                };
                if let EventPayload::MenuPick(index) = event.payload {
                    handler(&(index as usize), window, cx);
                }
            })
        });
        host.on_event_channel(key, key, event_read(), picked);
        let closed = self
            .on_close
            .take()
            .map(|handler| -> NativeDispatch { Rc::new(move |_, window, cx| handler(window, cx)) });
        host.on_event_channel(key, key ^ CLOSE, event_read(), closed);
    }
}

/// Opens the menu on a long press or a secondary click inside `bounds`, or on a primary click
/// for a menu that opens on click. The point is kept relative to the region.
fn listen(opening: &Rc<Opening>, bounds: Bounds<Pixels>, on_click: bool, window: &mut Window) {
    let held = opening.clone();
    window.on_mouse_event(move |event: &LongPressEvent, phase, window, _| {
        if phase != DispatchPhase::Bubble
            || event.phase != TouchPhase::Started
            || !bounds.contains(&event.start_position)
        {
            return;
        }
        window.prevent_default();
        held.open(event.start_position - bounds.origin, window);
    });
    let held = opening.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Right
            && bounds.contains(&event.position)
        {
            held.open(event.position - bounds.origin, window);
        }
    });
    if on_click {
        let held = opening.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && bounds.contains(&event.position)
            {
                held.open(event.position - bounds.origin, window);
            }
        });
    }
}

impl IntoElement for NativeContextMenu {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
