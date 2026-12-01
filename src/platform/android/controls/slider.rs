//! `native_slider` as Material 3 Expressive's slider: the thin handle, the gap around it, stop
//! indicators at the ticks when it snaps, a detent haptic on each step. Horizontal drags stay
//! the slider's inside a GPUI scroll area (Kotlin's touch arbitration); `vertical(true)` is
//! Material's `VerticalSlider`. `control_size` is ignored: Material has one slider size.

use crate::controls::slider::NativeSlider;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::write_label;
use crate::platform::android::host::Props;

pub(crate) fn write(slider: &NativeSlider, name: Option<&str>, props: &mut Props<'_>) {
    let ticks = i32::try_from(slider.ticks).unwrap_or(i32::MAX);
    props
        .f64_range(Prop::Range, slider.min, slider.max)
        .f64(Prop::Value, slider.value)
        .i32(Prop::Ticks, ticks)
        .bool(Prop::SnapToTicks, slider.snap_to_ticks)
        .bool(Prop::Vertical, slider.vertical)
        .bool(Prop::Enabled, slider.enabled);
    write_label(props, name);
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::core::a11y::accessible_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::{fields, filling};
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    impl NativeElement for NativeSlider {
        type Host = NativeHost;

        /// A horizontal slider takes the width it is offered, as UIKit's does; a vertical one is
        /// Material's default length.
        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let axis = if self.vertical { "v" } else { "h" };
            let style = measured(window, Kind::Slider, &fields(&[axis]), (200., 48.));
            if self.vertical {
                style
            } else {
                filling(style, None)
            }
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Slider);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write(self, name.as_deref(), props));
            slot.on_change(ValueKind::Number, self.on_change.take());
        }
    }

    hosted_element!(NativeSlider);
}
