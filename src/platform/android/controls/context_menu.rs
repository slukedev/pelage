//! `native_context_menu`: a GPUI child whose long press (with the long-press haptic) or right
//! click opens a Material menu at the touch point, or at the element's top left; a tap opens it
//! with `opens_on_click`. The menu is a zero-sized Compose node at that point, so it never takes
//! touches from the child; it exists only while the menu is open.

use crate::core::menu::{MenuEntry, MenuOrigin};
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::host::Props;

/// The channel a closed menu reports on; picks come on 0.
pub(crate) const CLOSE: u16 = 1;

pub(crate) fn write(entries: &[MenuEntry], props: &mut Props<'_>) {
    props
        .menu(Prop::Menu, entries, &material_name)
        .bool(Prop::Expanded, true);
}

/// Where the menu opens: the touch for `Pointer`, the element's corner otherwise.
pub(crate) fn anchor(
    origin: MenuOrigin,
    element: gpui::Bounds<gpui::Pixels>,
    touch: gpui::Point<gpui::Pixels>,
) -> gpui::Point<gpui::Pixels> {
    match origin {
        MenuOrigin::Pointer => touch,
        MenuOrigin::ElementTopLeft => element.origin,
    }
}

#[cfg(target_os = "android")]
mod element {
    use std::cell::RefCell;
    use std::panic::Location;
    use std::rc::Rc;

    use gpui::{
        App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
        LayoutId, LongPressEvent, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
        TouchPhase, Window, size,
    };

    use super::*;
    use crate::controls::menu::NativeContextMenu;
    use crate::core::value::{Layer, element_key};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{EventPayload, NativeEvent, NativeHost, NativeRead};

    /// The menu while it is open: where, and with which rows.
    type Open = Rc<RefCell<Option<(Point<Pixels>, Vec<MenuEntry>)>>>;

    impl Element for NativeContextMenu {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            Some(self.id.clone())
        }

        fn source_location(&self) -> Option<&'static Location<'static>> {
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
            let Some(id) = id else { return };
            let open: Open = window.with_element_state(id, |held: Option<Open>, _| {
                let open = held.unwrap_or_default();
                (open.clone(), open)
            });
            let host = NativeHost::get(window, cx);
            let key = element_key(Some(id));

            if let Some((at, entries)) = open.borrow().clone() {
                let node = host.place::<NativeContextMenu>(
                    key,
                    Kind::ContextMenu,
                    Layer::Above,
                    Bounds::new(at, size(Pixels::ZERO, Pixels::ZERO)),
                    window.content_mask().bounds,
                );
                host.props(node, |props| write(&entries, props));
            }

            let pick: NativeRead = Rc::new(|event: &NativeEvent| match event.payload {
                EventPayload::MenuPick(index) => Box::new(index as usize),
                _ => Box::new(()),
            });
            let on_select = self.on_select.clone();
            let picked = open.clone();
            host.on_event_channel(
                key,
                key,
                pick,
                Some(Rc::new(move |value, window, cx| {
                    picked.borrow_mut().take();
                    window.refresh();
                    if let (Ok(index), Some(on_select)) = (value.downcast::<usize>(), &on_select) {
                        on_select(&index, window, cx);
                    }
                })),
            );
            let on_close = self.on_close.clone();
            let closed = open.clone();
            host.on_event_channel(
                key,
                key ^ u64::from(CLOSE),
                Rc::new(|_: &NativeEvent| Box::new(())),
                Some(Rc::new(move |_, window, cx| {
                    if closed.borrow_mut().take().is_some() {
                        window.refresh();
                    }
                    if let Some(on_close) = &on_close {
                        on_close(window, cx);
                    }
                })),
            );

            let entries = self.entries.clone();
            let build = self.build.clone();
            let origin = self.origin;
            let show = Rc::new(
                move |touch: Point<Pixels>, window: &mut Window, cx: &mut App| {
                    let rows = match &build {
                        Some(build) => build(touch, window, cx),
                        None => entries.clone(),
                    };
                    if rows.is_empty() {
                        return;
                    }
                    *open.borrow_mut() = Some((anchor(origin, bounds, touch), rows));
                    window.refresh();
                },
            );
            let long_press = show.clone();
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase.bubble()
                    && event.phase == TouchPhase::Started
                    && bounds.contains(&event.start_position)
                    && !window.default_prevented()
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    long_press(event.start_position, window, cx);
                }
            });
            let right_click = show.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && event.button == MouseButton::Right
                    && bounds.contains(&event.position)
                {
                    cx.stop_propagation();
                    right_click(event.position, window, cx);
                }
            });
            if self.on_click {
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.bubble()
                        && event.button == MouseButton::Left
                        && bounds.contains(&event.position)
                    {
                        show(event.position, window, cx);
                    }
                });
            }
        }
    }

    impl IntoElement for NativeContextMenu {
        type Element = Self;

        fn into_element(self) -> Self {
            self
        }
    }
}
