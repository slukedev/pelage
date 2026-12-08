//! `pelage::kit` on Windows: Fluent's tokens, and a WinUI element the app made placed in
//! the window's islands like any built-in control.

use gpui::{App, Bounds, GlobalElementId, Pixels, Window};
use winui::bindings::UIElement;

use crate::core::element::snap_origin;
use crate::core::theme::Theme;
use crate::core::value::{Layer, element_key};
use crate::kit::Design;
use crate::platform::windows::design::fluent;
use crate::platform::windows::runtime;
use crate::platform::windows::surface::{Node, Slot, WinHost};

pub(crate) fn design(theme: &Theme) -> Design {
    fluent(theme)
}

/// Claims the slot for `id` and returns its element, made by `create` the first time; `None`
/// while the Windows App SDK runtime is unavailable.
pub(crate) fn place_view(
    id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    layer: Layer,
    window: &mut Window,
    cx: &mut App,
    create: &mut dyn FnMut() -> UIElement,
) -> Option<UIElement> {
    if !runtime::ready(cx) {
        return None;
    }
    let mut slot = Slot {
        id,
        key: element_key(Some(id)),
        host: WinHost::get(window, cx),
        bounds,
        mask,
    };
    snap_origin(&mut slot, window.scale_factor());
    let key = slot.key;
    let element = slot
        .host
        .claim(key, layer, None, slot.bounds, slot.mask, |surface| {
            let element = create();
            match surface.element(element.clone()) {
                Node::Inert => (None, Node::Inert),
                node => (Some(element), node),
            }
        });
    slot.host.record(key);
    element
}

pub(crate) fn same_view(a: &UIElement, b: &UIElement) -> bool {
    a == b
}
