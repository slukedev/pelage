//! `pelage::kit` on macOS: the tokens resolved through `NSColor`, and a view the app made
//! placed through the window's host like any AppKit control.

use gpui::{App, Bounds, GlobalElementId, Pixels, Window};
use objc2::rc::Retained;
use objc2_app_kit::NSView;

use crate::core::element::snap_origin;
use crate::core::theme::Theme;
use crate::core::value::{Layer, element_key};
use crate::kit::Design;
use crate::platform::apple::design::mac;
use crate::platform::macos::host::{NativeHost, Slot};
use crate::platform::macos::system::tokens::system_color;

pub(crate) fn design(theme: &Theme) -> Design {
    mac(theme, system_color)
}

/// Claims the slot for `id` and returns its view, made by `create` the first time.
pub(crate) fn place_view(
    id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    layer: Layer,
    window: &mut Window,
    cx: &mut App,
    create: &mut dyn FnMut() -> Retained<NSView>,
) -> Option<Retained<NSView>> {
    let mut slot = Slot {
        id,
        key: element_key(Some(id)),
        host: NativeHost::get(window, cx),
        bounds,
        mask,
    };
    snap_origin(&mut slot, window.scale_factor());
    Some(slot.place(layer, |_, _| create()))
}

pub(crate) fn same_view(a: &Retained<NSView>, b: &Retained<NSView>) -> bool {
    std::ptr::eq(Retained::as_ptr(a), Retained::as_ptr(b))
}
