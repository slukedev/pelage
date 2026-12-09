//! `pelage::kit` on iOS: the tokens resolved through `UIColor` and Dynamic Type, and a view
//! the app made placed through the window's host like any UIKit control, inside a hosted
//! scroll view or form when it sits in one.

use gpui::{App, Bounds, GlobalElementId, Pixels, Window};
use objc2::rc::Retained;
use objc2_ui_kit::UIView;

use crate::core::element::snap_origin;
use crate::core::theme::Theme;
use crate::core::value::{Layer, element_key};
use crate::kit::Design;
use crate::platform::apple::design::phone;
use crate::platform::ios::host::{NativeHost, Slot};
use crate::platform::ios::system::tokens::system_color;

pub(crate) fn design(theme: &Theme) -> Design {
    phone(theme, system_color)
}

/// Claims the slot for `id` and returns its view, made by `create` the first time.
pub(crate) fn place_view(
    id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    layer: Layer,
    window: &mut Window,
    cx: &mut App,
    create: &mut dyn FnMut() -> Retained<UIView>,
) -> Option<Retained<UIView>> {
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

pub(crate) fn same_view(a: &Retained<UIView>, b: &Retained<UIView>) -> bool {
    std::ptr::eq(Retained::as_ptr(a), Retained::as_ptr(b))
}
