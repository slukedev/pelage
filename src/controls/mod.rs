mod button;
mod image;
mod label;
pub(crate) mod menu;
mod progress;
mod rule;
mod scroller;
mod slider;
mod small;
mod switch;
mod text_field;

use std::ffi::CStr;
use std::hash::Hash;

use gpui::{Length, Style, px, relative, size};
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSControl, NSControlSize, NSFont, NSImage, NSView};
use objc2_foundation::{MainThreadMarker, NSSize, NSString};

pub(crate) use crate::core::element::snap_origin;
pub(crate) use crate::core::value::{bool_handler, hash_of, number_handler};
use crate::platform::macos::appkit::fitting_size_keyed;
use crate::platform::macos::host::{ControlSize, Layer, Slot, wire};

pub use button::{
    ButtonBezel, CheckState, NativeButton, NativeCheckbox, NativeRadio, NativeSegmented,
    SegmentStyle, TrackingMode, native_button, native_checkbox, native_radio, native_segmented,
};
pub use image::{NativeImage, native_image, native_raster, native_symbol};
pub use label::{LabelAlign, NativeLabel, native_label};
pub use menu::{
    MenuEntry, MenuOrigin, MenuView, NativeContextMenu, NativePopup, native_context_menu,
    native_popup,
};
pub use progress::{
    LevelStyle, NativeLevel, NativeProgress, NativeSpinner, native_level, native_progress,
    native_spinner,
};
pub use rule::{NativeRule, native_rule};
pub use scroller::{NativeScrollBars, native_scroll_bars};
pub use slider::{NativeSlider, native_slider};
pub use small::{
    ColorWellStyle, DateElements, DatePickerStyle, NativeColorWell, NativeDatePicker,
    NativePathControl, NativeStepper, PathStyle, native_color_well, native_date_picker,
    native_path_control, native_stepper,
};
pub use switch::{NativeSwitch, native_switch};
pub use text_field::{
    NativeTextField, native_combo_box, native_search_field, native_secure_field, native_text_field,
};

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

fn with_width(mut style: Style, width: Option<Length>) -> Style {
    if let Some(width) = width {
        style.size.width = width;
    }
    style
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
