use gpui::{App, Length, Style, Window, px, relative, size};
use winui::bindings::{
    NumberBox, NumberBoxSpinButtonPlacementMode, Orientation, ProgressBar, ProgressRing, RangeBase,
    RatingControl, Slider, TickPlacement, ToggleSwitch,
};
use winui::windows_core::{Interface, Result};

use crate::controls::progress::*;
use crate::controls::slider::*;
use crate::controls::small::NativeStepper;
use crate::controls::switch::*;
use crate::core::value::{ControlSize, NativeValue, ValueKind};
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, fire, measured, place, sync_enabled, with_width,
};
use crate::platform::windows::surface::Slot;
use crate::platform::windows::xaml::{changed, contain, report, text};

fn bits(value: f64) -> u64 {
    value.to_bits()
}

/// A range the app gave, made safe for XAML: finite, ordered and not empty.
fn sane_range(min: f64, max: f64) -> (f64, f64) {
    let finite = |v: f64, or: f64| if v.is_finite() { v } else { or };
    let (min, max) = (finite(min, -1e12), finite(max, 1e12));
    if min <= max { (min, max) } else { (max, min) }
}

fn sane_value(value: f64, (min, max): (f64, f64)) -> f64 {
    if value.is_nan() {
        min
    } else {
        value.clamp(min, max)
    }
}

#[derive(Default)]
struct SwitchShadow {
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Switch(Shared<ToggleSwitch, SwitchShadow>, Held<bool>);

impl NativeElement for NativeSwitch {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        measured(window, cx, "ToggleSwitch", (), (40., 32.), || {
            let switch = ToggleSwitch::new()?;
            bare_switch(&switch)?;
            switch.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Switch(live, held)) = place(&slot, cx, "ToggleSwitch", |events, key| {
            let switch = ToggleSwitch::new()?;
            bare_switch(&switch)?;
            let held = Held::default();
            let (user, events) = (held.clone(), events.clone());
            let toggled = switch.Toggled(move |sender, _| {
                contain("range.Toggled", || {
                    let Some(on) = sender
                        .as_ref()
                        .and_then(|sender| sender.cast::<ToggleSwitch>().ok())
                        .and_then(|switch| switch.IsOn().ok())
                    else {
                        return;
                    };
                    if user.user(on) {
                        user.sent(fire(&events, key, NativeValue::Bool(on)));
                    }
                })
            })?;
            let (live, element) = Live::new(switch, vec![toggled])?;
            Ok((Switch(live, held), element))
        }) else {
            return;
        };
        if held.write(self.on) {
            report("switch.on", held.quiet(|| live.x.SetIsOn(self.on)));
        }
        sync_enabled(
            &live.control,
            &mut live.shadow.borrow_mut().enabled,
            self.enabled,
        );
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Bool, held.acking(self.on_change.take()));
    }
}

/// A switch beside its own label, as a macOS switch is: no On/Off text and no header row.
fn bare_switch(switch: &ToggleSwitch) -> Result<()> {
    let empty = text("")?;
    switch.SetOnContent(&empty)?;
    switch.SetOffContent(&empty)?;
    let element: winui::bindings::FrameworkElement = switch.cast()?;
    element.SetMinWidth(0.)
}

crate::core::element::hosted_element!(NativeSwitch);

#[derive(Default)]
struct SliderShadow {
    range: Option<(u64, u64)>,
    ticks: Option<(usize, bool)>,
    vertical: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct SliderLive(Shared<Slider, SliderShadow>, Held<u64>);

impl NativeElement for NativeSlider {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let fitted = measured(window, cx, "Slider", self.vertical, (120., 32.), || {
            let slider = Slider::new()?;
            if self.vertical {
                slider.SetOrientation(Orientation::Vertical)?;
            }
            slider.cast()
        });
        // A slider takes the length it is given along its axis, as a macOS one does.
        let free: Length = relative(1.).into();
        Style {
            size: if self.vertical {
                size(fitted.size.width, free)
            } else {
                size(free, fitted.size.height)
            },
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(SliderLive(live, held)) = place(&slot, cx, "Slider", |events, key| {
            let slider = Slider::new()?;
            let held = Held::default();
            let (user, events) = (held.clone(), events.clone());
            let changed = slider.cast::<RangeBase>()?.ValueChanged(move |_, args| {
                contain("range.ValueChanged", || {
                    let Some(value) = args.as_ref().and_then(|args| args.NewValue().ok()) else {
                        return;
                    };
                    if user.user(bits(value)) {
                        user.sent(fire(&events, key, NativeValue::Number(value)));
                    }
                })
            })?;
            let (live, element) = Live::new(slider, vec![changed])?;
            Ok((SliderLive(live, held), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        let range = sane_range(self.min, self.max);
        let result = held.quiet(|| -> Result<()> {
            let base: RangeBase = live.x.cast()?;
            if changed(&mut shadow.vertical, self.vertical) {
                let orientation = if self.vertical {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                };
                live.x.SetOrientation(orientation)?;
            }
            // Range before value: XAML clamps the value into the range as it is written.
            if changed(&mut shadow.range, (bits(range.0), bits(range.1))) {
                held.forget();
                base.SetMinimum(range.0)?;
                base.SetMaximum(range.1)?;
                base.SetSmallChange((range.1 - range.0) / 100.)?;
            }
            if changed(&mut shadow.ticks, (self.ticks, self.snap_to_ticks)) {
                let span = range.1 - range.0;
                let step = if self.ticks > 1 {
                    span / (self.ticks - 1) as f64
                } else {
                    0.
                };
                live.x.SetTickFrequency(step)?;
                let placement = if self.ticks > 1 {
                    TickPlacement::Outside
                } else {
                    TickPlacement::None
                };
                live.x.SetTickPlacement(placement)?;
                let snap = self.snap_to_ticks && self.ticks > 1;
                live.x
                    .SetStepFrequency(if snap { step } else { span / 1000. })?;
                live.x.SetSnapsTo(if snap {
                    winui::bindings::SliderSnapsTo::Ticks
                } else {
                    winui::bindings::SliderSnapsTo::StepValues
                })?;
            }
            let value = sane_value(self.value, range);
            if held.write(bits(value)) {
                base.SetValue(value)?;
            }
            Ok(())
        });
        report("slider.sync", result);
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Number, held.acking(self.on_change.take()));
    }
}

crate::core::element::hosted_element!(NativeSlider);

#[derive(Default)]
struct StepperShadow {
    range: Option<(u64, u64, u64)>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Stepper(Shared<NumberBox, StepperShadow>, Held<u64>);

impl NativeElement for NativeStepper {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        measured(window, cx, "NumberBox", (), (120., 32.), || {
            let number = NumberBox::new()?;
            number.SetSpinButtonPlacementMode(NumberBoxSpinButtonPlacementMode::Inline)?;
            number.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Stepper(live, held)) = place(&slot, cx, "NumberBox", |events, key| {
            let number = NumberBox::new()?;
            number.SetSpinButtonPlacementMode(NumberBoxSpinButtonPlacementMode::Inline)?;
            let held = Held::default();
            let (user, events) = (held.clone(), events.clone());
            let changed = number.ValueChanged(move |_, args| {
                contain("range.ValueChanged", || {
                    // A cleared box reports NaN; the app's value comes back on the next paint.
                    let Some(value) = args
                        .as_ref()
                        .and_then(|args| args.NewValue().ok())
                        .filter(|value| value.is_finite())
                    else {
                        return;
                    };
                    if user.user(bits(value)) {
                        user.sent(fire(&events, key, NativeValue::Number(value)));
                    }
                })
            })?;
            let (live, element) = Live::new(number, vec![changed])?;
            Ok((Stepper(live, held), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        let range = sane_range(self.min, self.max);
        let increment = if self.increment.is_finite() && self.increment > 0. {
            self.increment
        } else {
            1.
        };
        let result = held.quiet(|| -> Result<()> {
            if changed(
                &mut shadow.range,
                (bits(range.0), bits(range.1), bits(increment)),
            ) {
                held.forget();
                live.x.SetMinimum(range.0)?;
                live.x.SetMaximum(range.1)?;
                live.x.SetSmallChange(increment)?;
                live.x.SetLargeChange(increment * 10.)?;
            }
            let value = sane_value(self.value, range);
            if held.write(bits(value)) {
                live.x.SetValue(value)?;
            }
            Ok(())
        });
        report("stepper.sync", result);
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Number, held.acking(self.on_change.take()));
    }
}

crate::core::element::hosted_element!(NativeStepper);

#[derive(Default)]
struct ProgressShadow {
    value: Option<u64>,
    indeterminate: Option<bool>,
    state: Option<(bool, bool)>,
}

#[derive(Clone)]
struct Bar(Shared<ProgressBar, ProgressShadow>);

fn sync_bar(live: &Live<ProgressBar, ProgressShadow>, fraction: f64, indeterminate: bool) {
    let shadow = &mut *live.shadow.borrow_mut();
    let result = (|| -> Result<()> {
        if changed(&mut shadow.indeterminate, indeterminate) {
            live.x.SetIsIndeterminate(indeterminate)?;
        }
        let value = if fraction.is_finite() {
            fraction.clamp(0., 1.) * 100.
        } else {
            0.
        };
        if changed(&mut shadow.value, bits(value)) {
            live.x.cast::<RangeBase>()?.SetValue(value)?;
        }
        Ok(())
    })();
    report("progress.sync", result);
}

fn place_bar(slot: &Slot, cx: &App) -> Option<Bar> {
    place(slot, cx, "ProgressBar", |_, _| {
        let bar = ProgressBar::new()?;
        let range: RangeBase = bar.cast()?;
        range.SetMinimum(0.)?;
        range.SetMaximum(100.)?;
        let (live, element) = Live::new(bar, Vec::new())?;
        Ok((Bar(live), element))
    })
}

impl NativeElement for NativeProgress {
    type Host = WinHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        // Fluent's bar is 3 epx; a little room keeps its rounded ends and the indeterminate dash.
        Style {
            size: size(self.width, px(6.).into()),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, cx: &mut App) {
        if let Some(Bar(live)) = place_bar(&slot, cx) {
            sync_bar(&live, self.fraction, self.indeterminate);
        }
    }
}

crate::core::element::hosted_element!(NativeProgress);

#[derive(Default)]
struct RingShadow {
    active: Option<bool>,
    done: Option<Option<u32>>,
}

#[derive(Clone)]
struct Ring(Shared<ProgressRing, RingShadow>);

fn ring_side(size: ControlSize) -> f32 {
    match size {
        ControlSize::Mini => 12.,
        ControlSize::Small => 16.,
        ControlSize::Regular => 32.,
        ControlSize::Large | ControlSize::ExtraLarge => 48.,
    }
}

impl NativeElement for NativeSpinner {
    type Host = WinHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let side = ring_side(self.control_size);
        Style {
            size: size(px(side).into(), px(side).into()),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        // A ring scrolled out of view stops, so nothing animates unseen.
        let visible = !slot.bounds.intersect(&slot.mask).is_empty();
        let Some(Ring(live)) = place(&slot, cx, "ProgressRing", |_, _| {
            let ring = ProgressRing::new()?;
            ring.SetMinimum(0.)?;
            ring.SetMaximum(1.)?;
            let (live, element) = Live::new(ring, Vec::new())?;
            Ok((Ring(live), element))
        }) else {
            return;
        };
        let done = self.done();
        let mut shadow = live.shadow.borrow_mut();
        if changed(&mut shadow.done, done.map(f32::to_bits)) {
            let result = live
                .x
                .SetIsIndeterminate(done.is_none())
                .and_then(|_| match done {
                    Some(done) => live.x.SetValue(f64::from(done)),
                    None => Ok(()),
                });
            report("spinner.fraction", result);
        }
        if changed(&mut shadow.active, visible) {
            report("spinner.active", live.x.SetIsActive(visible));
        }
    }
}

crate::core::element::hosted_element!(NativeSpinner);

#[derive(Default)]
struct RatingShadow {
    max: Option<i32>,
    read_only: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Rating(Shared<RatingControl, RatingShadow>, Held<u64>);

impl NativeLevel {
    fn fraction(&self) -> f64 {
        let (min, max) = sane_range(self.min, self.max);
        if max - min <= f64::EPSILON {
            return 0.;
        }
        (sane_value(self.value, (min, max)) - min) / (max - min)
    }

    /// Fluent's paused (amber) and error (red) bar stand for macOS's warning and critical levels.
    fn states(&self) -> (bool, bool) {
        let past = |mark: Option<f64>| mark.is_some_and(|mark| self.value >= mark);
        let critical = past(self.critical);
        (past(self.warning) && !critical, critical)
    }
}

impl NativeElement for NativeLevel {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        if self.style != LevelStyle::Rating {
            let width = self.width.unwrap_or_else(|| relative(1.).into());
            return Style {
                size: size(width, px(6.).into()),
                ..Default::default()
            };
        }
        let stars = sane_range(self.min, self.max).1.clamp(1., 20.).round() as i32;
        let fitted = measured(
            window,
            cx,
            "RatingControl",
            stars,
            (stars as f32 * 20., 32.),
            || {
                let rating = RatingControl::new()?;
                rating.SetMaxRating(stars)?;
                rating.cast()
            },
        );
        with_width(fitted, self.width)
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        if self.style != LevelStyle::Rating {
            if let Some(Bar(live)) = place_bar(&slot, cx) {
                sync_bar(&live, self.fraction(), false);
                let state = self.states();
                let shadow = &mut *live.shadow.borrow_mut();
                if changed(&mut shadow.state, state) {
                    let result = live
                        .x
                        .SetShowPaused(state.0)
                        .and_then(|()| live.x.SetShowError(state.1));
                    report("level.state", result);
                }
            }
            return;
        }
        let slot = super::snapped(slot, window);
        let Some(Rating(live, held)) = place(&slot, cx, "RatingControl", |events, key| {
            let rating = RatingControl::new()?;
            rating.SetIsClearEnabled(false)?;
            let held = Held::default();
            let (user, events) = (held.clone(), events.clone());
            let changed = rating.ValueChanged(move |sender, _| {
                contain("range.ValueChanged", || {
                    let Some(value) = sender.as_ref().and_then(|rating| rating.Value().ok()) else {
                        return;
                    };
                    if user.user(bits(value)) {
                        user.sent(fire(&events, key, NativeValue::Number(value)));
                    }
                })
            })?;
            let (live, element) = Live::new(rating, vec![changed])?;
            Ok((Rating(live, held), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        let (min, max) = sane_range(self.min, self.max);
        let stars = max.clamp(1., 20.).round() as i32;
        let result = held.quiet(|| -> Result<()> {
            if changed(&mut shadow.max, stars) {
                live.x.SetMaxRating(stars)?;
            }
            if changed(&mut shadow.read_only, !self.editable) {
                live.x.SetIsReadOnly(!self.editable)?;
            }
            let value = sane_value(self.value, (min, max));
            if held.write(bits(value)) {
                live.x.SetValue(value)?;
            }
            Ok(())
        });
        report("rating.sync", result);
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        slot.on_change(ValueKind::Number, held.acking(self.on_change.take()));
    }
}

crate::core::element::hosted_element!(NativeLevel);
