use gpui::{App, Style, Window, px, size};
use objc2_app_kit::{
    NSControlSize, NSLevelIndicator, NSLevelIndicatorStyle, NSProgressIndicator,
    NSProgressIndicatorStyle,
};

use crate::controls::progress::*;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{
    axis, fitting_size_of, measured, place_control, sync_enabled,
};
use crate::platform::macos::host::{Layer, NativeHost, Slot, ValueKind, hosted_element};

impl LevelStyle {
    fn appkit(self) -> NSLevelIndicatorStyle {
        match self {
            Self::Rating => NSLevelIndicatorStyle::Rating,
            Self::ContinuousCapacity => NSLevelIndicatorStyle::ContinuousCapacity,
            Self::DiscreteCapacity => NSLevelIndicatorStyle::DiscreteCapacity,
            Self::Relevancy => NSLevelIndicatorStyle::Relevancy,
        }
    }
}

impl NativeElement for NativeProgress {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let fitting = fitting_size_of("NSProgressIndicator.bar", self.control_size, |mtm| {
            let bar = NSProgressIndicator::new(mtm);
            bar.setStyle(NSProgressIndicatorStyle::Bar);
            bar.setControlSize(self.control_size.into());
            bar.sizeToFit();
            bar.fittingSize()
        });
        Style {
            size: size(self.width, px(fitting.height as f32).into()),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let indeterminate = self.indeterminate;
        let bar = slot.place(Layer::Above, |mtm, _| {
            let bar = NSProgressIndicator::new(mtm);
            bar.setStyle(NSProgressIndicatorStyle::Bar);
            bar.setMinValue(0.);
            bar.setMaxValue(1.);
            bar.setIndeterminate(indeterminate);
            if indeterminate {
                unsafe { bar.startAnimation(None) };
            }
            bar
        });
        let control_size = NSControlSize::from(self.control_size);
        if bar.controlSize() != control_size {
            bar.setControlSize(control_size);
        }
        if bar.isIndeterminate() != indeterminate {
            bar.setIndeterminate(indeterminate);
            unsafe {
                if indeterminate {
                    bar.startAnimation(None);
                } else {
                    bar.stopAnimation(None);
                }
            }
        }
        if !indeterminate {
            let wanted = self.fraction.clamp(0., 1.);
            if bar.doubleValue() != wanted {
                bar.setDoubleValue(wanted);
            }
        }
    }
}

hosted_element!(NativeProgress);

impl NativeElement for NativeSpinner {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("NSProgressIndicator.spinning", self.control_size, |mtm| {
            let spinner = NSProgressIndicator::new(mtm);
            spinner.setStyle(NSProgressIndicatorStyle::Spinning);
            spinner.setControlSize(self.control_size.into());
            spinner.sizeToFit();
            spinner.fittingSize()
        })
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let control_size = NSControlSize::from(self.control_size);
        let spinner = slot.place(Layer::Above, |mtm, _| {
            let spinner = NSProgressIndicator::new(mtm);
            spinner.setStyle(NSProgressIndicatorStyle::Spinning);
            spinner.setIndeterminate(true);
            spinner.setMinValue(0.);
            spinner.setMaxValue(1.);
            spinner.setControlSize(control_size);
            spinner.setDisplayedWhenStopped(true);
            unsafe { spinner.startAnimation(None) };
            spinner
        });
        if spinner.controlSize() != control_size {
            spinner.setControlSize(control_size);
        }
        let done = self.done();
        if spinner.isIndeterminate() != done.is_none() {
            spinner.setIndeterminate(done.is_none());
            // SAFETY: plain AppKit calls on the spinner this slot owns, on the main thread.
            unsafe {
                if done.is_none() {
                    spinner.startAnimation(None);
                } else {
                    spinner.stopAnimation(None);
                }
            }
        }
        if let Some(done) = done.map(f64::from) {
            if spinner.doubleValue() != done {
                spinner.setDoubleValue(done);
            }
        }
    }
}

hosted_element!(NativeSpinner);

impl NativeElement for NativeLevel {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (self.style as u8, self.min.to_bits(), self.max.to_bits());
        let fitting = fitting_size_of("NSLevelIndicator", inputs, |mtm| {
            let probe = NSLevelIndicator::new(mtm);
            probe.setLevelIndicatorStyle(self.style.appkit());
            probe.setMinValue(self.min);
            probe.setMaxValue(self.max);
            probe.fittingSize()
        });
        Style {
            size: size(
                self.width.unwrap_or_else(|| axis(fitting.width)),
                px(fitting.height as f32).into(),
            ),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let level = place_control(&slot, NSLevelIndicator::new);
        let style = self.style.appkit();
        if level.levelIndicatorStyle() != style {
            level.setLevelIndicatorStyle(style);
        }
        if level.minValue() != self.min {
            level.setMinValue(self.min);
        }
        if level.maxValue() != self.max {
            level.setMaxValue(self.max);
        }
        let warning = self.warning.unwrap_or(self.max);
        if level.warningValue() != warning {
            level.setWarningValue(warning);
        }
        let critical = self.critical.unwrap_or(self.max);
        if level.criticalValue() != critical {
            level.setCriticalValue(critical);
        }
        if level.isEditable() != self.editable {
            level.setEditable(self.editable);
            level.setContinuous(self.editable);
        }
        sync_enabled(&level, self.enabled);
        let wanted = self.value.clamp(self.min, self.max);
        if level.doubleValue() != wanted {
            level.setDoubleValue(wanted);
        }
        slot.on_change(ValueKind::Number, self.on_change.take());
    }
}

hosted_element!(NativeLevel);
