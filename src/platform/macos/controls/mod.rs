mod button;
mod image;
mod label;
mod link;
pub(crate) mod menu;
mod progress;
mod rule;
mod scroller;
mod slider;
mod small;
mod switch;
mod tabs;
mod text_field;
mod text_view;

use std::ffi::CStr;
use std::hash::Hash;

use gpui::{Length, SharedString, Style, px, relative, size};
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSAccessibility, NSControl, NSControlSize, NSFont, NSImage, NSView};
use objc2_foundation::{MainThreadMarker, NSSize, NSString};

pub(crate) use crate::controls::with_width;
use crate::core::a11y::titled_name;
pub(crate) use crate::core::element::snap_origin;
pub(crate) use crate::core::value::CheckState;
pub(crate) use crate::core::value::hash_of;
use crate::platform::macos::appkit::fitting_size_keyed;
use crate::platform::macos::host::{ControlSize, Layer, Slot, wire};

fn axis(reported: f64) -> Length {
    if reported > 0. {
        px(reported as f32).into()
    } else {
        relative(1.).into()
    }
}

fn fitting_size_of(
    class: &'static str,
    inputs: impl Hash,
    measure: impl FnOnce(MainThreadMarker) -> NSSize,
) -> NSSize {
    fitting_size_keyed(class, hash_of(inputs), measure)
}

fn measured(
    class: &'static str,
    inputs: impl Hash,
    measure: impl FnOnce(MainThreadMarker) -> NSSize,
) -> Style {
    let fitting = fitting_size_of(class, inputs, measure);
    Style {
        size: size(axis(fitting.width), axis(fitting.height)),
        ..Default::default()
    }
}

fn place_control<V>(slot: &Slot, new: impl FnOnce(MainThreadMarker) -> Retained<V>) -> Retained<V>
where
    V: Message + AsRef<NSView> + AsRef<NSControl> + 'static,
{
    slot.place(Layer::Above, |mtm, target| {
        let control = new(mtm);
        let wired: &NSControl = (*control).as_ref();
        wire(wired, target, slot.key);
        control
    })
}

fn sync_enabled(control: &NSControl, enabled: bool) {
    if control.isEnabled() != enabled {
        control.setEnabled(enabled);
    }
}

/// The app's name, else its form row's for a control without a `title`; with neither, AppKit
/// derives one, as it does from a title.
fn sync_accessible_label(view: &NSView, own: Option<&SharedString>, title: &str) {
    let Some(wanted) = titled_name(own, title) else {
        // A label equal to the title is AppKit's own, as a symbol's description is.
        if view
            .accessibilityLabel()
            .is_some_and(|current| !nsstring_is(&current, title))
        {
            view.setAccessibilityLabel(None);
        }
        return;
    };
    if !view
        .accessibilityLabel()
        .is_some_and(|current| nsstring_is(&current, &wanted))
    {
        view.setAccessibilityLabel(Some(&NSString::from_str(&wanted)));
    }
}

fn sync_control_size(control: &NSControl, size: ControlSize) {
    let size = NSControlSize::from(size);
    if control.controlSize() != size {
        control.setControlSize(size);
    }
}

fn sync_font_size(control: &NSControl, size: Option<f64>) {
    let Some(size) = size else {
        return;
    };
    if control.font().map(|font| font.pointSize()) != Some(size) {
        control.setFont(Some(&NSFont::systemFontOfSize(size)));
    }
}

fn nsstring_is(text: &NSString, want: &str) -> bool {
    let ptr = text.UTF8String();
    if ptr.is_null() {
        return want.is_empty();
    }
    unsafe { CStr::from_ptr(ptr) }.to_bytes() == want.as_bytes()
}

fn symbol_image(name: &str, description: Option<&str>) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        description.map(NSString::from_str).as_deref(),
    )
}
