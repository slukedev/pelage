use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Style, Window};
use objc2_app_kit::NSSlider;

use crate::controls::slider::*;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{
    measured, place_control, sync_accessible_label, sync_control_size, sync_enabled,
};
use crate::platform::macos::host::{
    NativeHandler, NativeHost, NativeValue, Slot, ValueKind, hosted_element,
};

/// The value last written. `doubleValue` does not round-trip under snapping or clamping.
#[derive(Clone, Default)]
struct Held(Rc<Cell<Option<f64>>>);

impl NativeElement for NativeSlider {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (self.control_size, self.vertical, self.ticks > 0);
        measured("NSSlider", inputs, |mtm| {
            let slider = NSSlider::new(mtm);
            slider.setControlSize(self.control_size.into());
            if self.vertical {
                slider.setVertical(true);
            }
            if self.ticks > 0 {
                slider.setNumberOfTickMarks(self.ticks as isize);
            }
            slider.fittingSize()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let held = window.with_element_state::<Held, _>(slot.id, |state, _| {
            let state = state.unwrap_or_default();
            (state.clone(), state)
        });
        let slider = place_control(&slot, |mtm| {
            let slider = NSSlider::new(mtm);
            slider.setContinuous(true);
            held.0.set(None);
            slider
        });

        if slider.isVertical() != self.vertical {
            slider.setVertical(self.vertical);
        }
        sync_control_size(&slider, self.control_size);
        // Range before value: the value is clamped into the range as it is written.
        if slider.minValue() != self.min {
            slider.setMinValue(self.min);
            held.0.set(None);
        }
        if slider.maxValue() != self.max {
            slider.setMaxValue(self.max);
            held.0.set(None);
        }
        if slider.numberOfTickMarks() != self.ticks as isize {
            slider.setNumberOfTickMarks(self.ticks as isize);
        }
        let snap = self.snap_to_ticks && self.ticks > 0;
        if slider.allowsTickMarkValuesOnly() != snap {
            slider.setAllowsTickMarkValuesOnly(snap);
        }
        let wanted = self.value.clamp(self.min, self.max);
        if held.0.get() != Some(wanted) {
            slider.setDoubleValue(wanted);
            held.0.set(Some(wanted));
        }
        sync_enabled(&slider, self.enabled);
        sync_accessible_label(&slider, self.accessible_label.as_ref(), "");

        let handler = self.on_change.take().map(|handler| -> NativeHandler {
            let held = held.0.clone();
            Rc::new(move |value, window, cx| {
                if let NativeValue::Number(number) = value {
                    held.set(Some(number));
                }
                handler(value, window, cx);
            })
        });
        slot.on_change(ValueKind::Number, handler);
    }
}

hosted_element!(NativeSlider);
