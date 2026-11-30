use std::cell::Cell;
use std::rc::Rc;

use gpui::{App, Style, Window};
use objc2::runtime::NSObjectProtocol;
use objc2::sel;
use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::{UIControlEvents, UISlider, UISliderTrackConfiguration};

use crate::controls::slider::*;
use crate::core::element::NativeElement;
use crate::platform::ios::controls::{
    measured, place_control, sync_accessible_label, sync_enabled,
};
use crate::platform::ios::host::{
    NativeHandler, NativeHost, NativeValue, Slot, ValueKind, hosted_element,
};
use crate::platform::ios::plan::snap;

/// The value last written. `value` does not round-trip through UIKit's `float`.
#[derive(Clone, Default)]
struct Held(Rc<Cell<Option<f64>>>);

/// Ticks are UIKit's own on iOS 26, which also plays the detent haptic as the thumb crosses
/// one; `vertical` is ignored, as iOS has no vertical slider.
impl NativeElement for NativeSlider {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("UISlider", (), 0., |mtm| {
            UISlider::new(mtm).intrinsicContentSize()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let held = window.with_element_state::<Held, _>(slot.id, |state, _| {
            let state = state.unwrap_or_default();
            (state.clone(), state)
        });
        let slider = place_control(&slot, UIControlEvents::ValueChanged, |mtm| {
            let slider = UISlider::new(mtm);
            slider.setContinuous(true);
            held.0.set(None);
            slider
        });

        // Range before value: the value is clamped into the range as it is written.
        let (min, max) = (self.min as f32, self.max as f32);
        if slider.minimumValue() != min {
            slider.setMinimumValue(min);
            held.0.set(None);
        }
        if slider.maximumValue() != max {
            slider.setMaximumValue(max);
            held.0.set(None);
        }
        let snaps = self.snap_to_ticks && self.ticks > 1;
        sync_ticks(&slider, self.ticks, snaps);
        let wanted = self
            .value
            .clamp(self.min.min(self.max), self.max.max(self.min));
        if held.0.get() != Some(wanted) {
            slider.setValue(wanted as f32);
            held.0.set(Some(wanted));
        }
        sync_enabled(&slider, self.enabled);
        sync_accessible_label(&slider, self.accessible_label.as_ref(), "");

        let (lo, hi, ticks) = (self.min, self.max, self.ticks);
        let handler = self.on_change.take().map(|handler| -> NativeHandler {
            let held = held.0.clone();
            Rc::new(move |value, window, cx| {
                let value = match value {
                    NativeValue::Number(number) if snaps => {
                        NativeValue::Number(snap(number, lo, hi, ticks))
                    }
                    other => other,
                };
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

fn sync_ticks(slider: &UISlider, ticks: usize, snaps: bool) {
    if !slider.respondsToSelector(sel!(setTrackConfiguration:)) {
        return;
    }
    let current = slider.trackConfiguration();
    let have = current.as_ref().map(|configuration| {
        (
            configuration.ticks().count(),
            configuration.allowsTickValuesOnly(),
        )
    });
    let want = (ticks > 1).then_some((ticks, snaps));
    if have == want {
        return;
    }
    let configuration = want.map(|(ticks, snaps)| {
        let configuration = UISliderTrackConfiguration::configurationWithNumberOfTicks(
            ticks as isize,
            MainThreadMarker::from(slider),
        );
        configuration.setAllowsTickValuesOnly(snaps);
        configuration
    });
    slider.setTrackConfiguration(configuration.as_deref());
}
