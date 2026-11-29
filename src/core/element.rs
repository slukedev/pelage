//! The two ways a control becomes a GPUI element.
//!
//! - Hosted ([`NativeElement`], `hosted_element!`): macOS and Windows. Layout asks the platform
//!   for the control's fitting size; paint claims a [`Slot`] in the window's host, which keeps the
//!   platform view in place over GPUI's.
//! - Composed ([`ComposedElement`], `composed_element!`): Linux. The control renders GPUI
//!   elements drawn to the platform's spec, and layout and paint go to them.

use gpui::{AnyElement, App, Bounds, GlobalElementId, Pixels, Style, Window};

/// The per-window host a hosted element paints into.
pub trait WindowHost: Clone {
    fn get(window: &mut Window, cx: &mut App) -> Self;
}

/// Where a hosted element paints this frame: its key, its bounds and the visible part of them.
pub struct Slot<'a, H> {
    pub id: &'a GlobalElementId,
    pub key: u64,
    pub host: H,
    pub bounds: Bounds<Pixels>,
    pub mask: Bounds<Pixels>,
}

pub trait NativeElement {
    type Host: WindowHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style;
    fn paint(&mut self, slot: Slot<'_, Self::Host>, window: &mut Window, cx: &mut App);
}

pub trait ComposedElement {
    /// Called once per frame; interaction state lives in GPUI's keyed element state.
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement;
}

/// Implements `Element` and `IntoElement` for a [`NativeElement`] with an `id: ElementId` field.
// Linux composes its controls, so it hosts no views.
#[cfg_attr(target_os = "linux", allow(unused_macros))]
macro_rules! hosted_element {
    ($ty:ty) => {
        impl gpui::Element for $ty {
            type RequestLayoutState = ();
            type PrepaintState = ();

            fn id(&self) -> Option<gpui::ElementId> {
                Some(self.id.clone())
            }

            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }

            fn request_layout(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) -> (gpui::LayoutId, ()) {
                let style = $crate::core::element::NativeElement::layout(self, window, cx);
                (window.request_layout(style, [], cx), ())
            }

            fn prepaint(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                _: gpui::Bounds<gpui::Pixels>,
                _: &mut (),
                _: &mut gpui::Window,
                _: &mut gpui::App,
            ) {
            }

            fn paint(
                &mut self,
                id: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                bounds: gpui::Bounds<gpui::Pixels>,
                _: &mut (),
                _: &mut (),
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) {
                let slot = $crate::core::element::Slot {
                                    id: id.expect("native components always return an ElementId"),
                                    key: $crate::core::value::element_key(id),
                                    host: <<$ty as $crate::core::element::NativeElement>::Host as
                                        $crate::core::element::WindowHost>::get(window, cx),
                                    bounds,
                                    mask: window.content_mask().bounds,
                                };
                $crate::core::element::NativeElement::paint(self, slot, window, cx);
            }
        }

        impl gpui::IntoElement for $ty {
            type Element = Self;

            fn into_element(self) -> Self {
                self
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use hosted_element;

/// Implements `Element` and `IntoElement` for a [`ComposedElement`] with an `id: ElementId` field.
#[allow(unused_macros)]
macro_rules! composed_element {
    ($ty:ty) => {
        impl gpui::Element for $ty {
            type RequestLayoutState = gpui::AnyElement;
            type PrepaintState = ();

            fn id(&self) -> Option<gpui::ElementId> {
                Some(self.id.clone())
            }

            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }

            fn request_layout(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) -> (gpui::LayoutId, gpui::AnyElement) {
                let mut child = $crate::core::element::ComposedElement::render(self, window, cx);
                (child.request_layout(window, cx), child)
            }

            fn prepaint(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                _: gpui::Bounds<gpui::Pixels>,
                child: &mut gpui::AnyElement,
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) {
                child.prepaint(window, cx);
            }

            fn paint(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                _: gpui::Bounds<gpui::Pixels>,
                child: &mut gpui::AnyElement,
                _: &mut (),
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) {
                child.paint(window, cx);
            }
        }

        impl gpui::IntoElement for $ty {
            type Element = Self;

            fn into_element(self) -> Self {
                self
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use composed_element;

/// Forwards layout and paint to a wrapped `child: AnyElement`, painting through `Self::paint`.
#[cfg_attr(target_os = "linux", allow(unused_macros))]
macro_rules! wrapper_element {
    ($ty:ty $(, before_layout: $before:path)?) => {
        impl gpui::Element for $ty {
            type RequestLayoutState = ();
            type PrepaintState = ();

            fn id(&self) -> Option<gpui::ElementId> {
                None
            }

            fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
                None
            }

            fn request_layout(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) -> (gpui::LayoutId, ()) {
                $($before(window, cx);)?
                (self.child.request_layout(window, cx), ())
            }

            fn prepaint(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                _: gpui::Bounds<gpui::Pixels>,
                _: &mut (),
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) {
                self.child.prepaint(window, cx);
            }

            fn paint(
                &mut self,
                _: Option<&gpui::GlobalElementId>,
                _: Option<&gpui::InspectorElementId>,
                bounds: gpui::Bounds<gpui::Pixels>,
                _: &mut (),
                _: &mut (),
                window: &mut gpui::Window,
                cx: &mut gpui::App,
            ) {
                <$ty>::paint(self, bounds, window, cx);
            }
        }

        impl gpui::IntoElement for $ty {
            type Element = Self;

            fn into_element(self) -> Self {
                self
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use wrapper_element;

#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
pub(crate) fn full_size() -> Style {
    Style {
        size: gpui::Size::full(),
        ..Default::default()
    }
}

/// A fractional origin blurs a hosted control's strokes and glyphs.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) fn snap_origin<H>(slot: &mut Slot<'_, H>, scale: f32) {
    let snap = |v: Pixels| gpui::px((f32::from(v) * scale).round() / scale);
    slot.bounds.origin = slot.bounds.origin.map(snap);
}
