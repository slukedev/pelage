//! `native_progress` as Material 3 Expressive's wavy linear indicator (flat while indeterminate
//! it is the Expressive indeterminate track), `native_spinner` as the Expressive
//! `LoadingIndicator` (morphing shapes) or, with a fraction, the wavy circular indicator, and
//! `native_level` as a row of stars (rating) or a linear meter coloured by its thresholds.

use crate::controls::progress::{LevelStyle, NativeLevel, NativeProgress, NativeSpinner};
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::control_size;
use crate::platform::android::host::Props;

/// A fraction that is safe to draw: finite, within 0 to 1.
fn fraction(value: f64) -> f64 {
    if value.is_nan() {
        0.
    } else {
        value.clamp(0., 1.)
    }
}

pub(crate) fn write_progress(progress: &NativeProgress, props: &mut Props<'_>) {
    props
        .f64(Prop::Value, fraction(progress.fraction))
        .bool(Prop::Indeterminate, progress.indeterminate)
        .i32(Prop::ControlSize, control_size(progress.control_size));
}

pub(crate) fn write_spinner(spinner: &NativeSpinner, props: &mut Props<'_>) {
    props
        .opt(Prop::Value, spinner.done().map(f64::from), Props::f64)
        .bool(Prop::Indeterminate, spinner.done().is_none())
        .i32(Prop::ControlSize, control_size(spinner.control_size));
}

/// Kotlin's `LevelStyle` mirrors these.
pub(crate) fn level_style(style: LevelStyle) -> i32 {
    match style {
        LevelStyle::Rating => 0,
        LevelStyle::ContinuousCapacity => 1,
        LevelStyle::DiscreteCapacity => 2,
        LevelStyle::Relevancy => 3,
    }
}

/// Stars a rating draws: one per whole step of its range, at least one, at most ten.
pub(crate) fn star_count(min: f64, max: f64) -> usize {
    let span = (max - min).round();
    if span.is_finite() && span >= 1. {
        (span as usize).min(10)
    } else {
        1
    }
}

pub(crate) fn write_level(level: &NativeLevel, props: &mut Props<'_>) {
    props
        .f64_range(Prop::Range, level.min, level.max)
        .f64(Prop::Value, level.value)
        .i32(Prop::LevelStyle, level_style(level.style))
        .opt(Prop::WarningValue, level.warning, Props::f64)
        .opt(Prop::CriticalValue, level.critical, Props::f64)
        .bool(Prop::Editable, level.editable)
        .bool(Prop::Enabled, level.enabled);
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::controls::with_width;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::{fields, filling};
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    /// `control_size` picks the track's thickness (Small and below thinner).
    impl NativeElement for NativeProgress {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let size = control_size(self.control_size).to_string();
            filling(
                measured(window, Kind::Progress, &fields(&[&size]), (200., 10.)),
                Some(self.width),
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Progress);
            slot.host.props(node, |props| write_progress(self, props));
        }
    }

    hosted_element!(NativeProgress);

    /// `control_size` picks the indicator's diameter.
    impl NativeElement for NativeSpinner {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let size = control_size(self.control_size).to_string();
            measured(window, Kind::Spinner, &fields(&[&size]), (48., 48.))
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Spinner);
            slot.host.props(node, |props| write_spinner(self, props));
        }
    }

    hosted_element!(NativeSpinner);

    impl NativeElement for NativeLevel {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let style = level_style(self.style).to_string();
            let stars = star_count(self.min, self.max).to_string();
            let measured = measured(window, Kind::Level, &fields(&[&style, &stars]), (120., 48.));
            if self.style == LevelStyle::Rating {
                with_width(measured, self.width)
            } else {
                filling(measured, self.width)
            }
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Level);
            slot.host.props(node, |props| write_level(self, props));
            slot.on_change(ValueKind::Number, self.on_change.take());
        }
    }

    hosted_element!(NativeLevel);
}
