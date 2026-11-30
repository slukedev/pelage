use std::rc::Rc;

use gpui::{App, Hsla, SharedString, Style, Window, relative, size};
use winui::bindings::{
    AutomationProperties, Border, BreadcrumbBar, Button, CalendarDatePicker, ColorPicker,
    ContentControl, Control, CornerRadius, Flyout, FlyoutBase, Orientation, StackPanel, TimePicker,
    UIElement,
};
use winui::windows_collections::IVector;
use winui::windows_core::{EventRevoker, IInspectable, Interface, Result};
use winui::windows_time::{DateTime, TimeSpan};

use crate::controls::small::*;
use crate::core::a11y::accessible_name;
use crate::core::value::NativeDispatch;
use crate::platform::windows::controls::{
    Held, Live, NativeElement, Shared, WinHost, measured, place, sync_enabled, text,
};
use crate::platform::windows::dates::{
    TICKS_PER_DAY, join_day, split_day, ticks_from_unix, unix_from_ticks,
};
use crate::platform::windows::pathbar::components;
use crate::platform::windows::surface::{Slot, pass};
use crate::platform::windows::xaml::{brush, changed, color, contain, hsla, report};

fn dispatch<T: 'static>(
    handler: Option<Rc<dyn Fn(&T, &mut Window, &mut App)>>,
) -> Option<NativeDispatch> {
    handler.map(|handler| -> NativeDispatch {
        Rc::new(move |value, window, cx| {
            if let Ok(value) = value.downcast::<T>() {
                handler(&value, window, cx);
            }
        })
    })
}

#[derive(Default)]
struct WellShadow {
    alpha: Option<bool>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct Well(
    Shared<Button, WellShadow>,
    Border,
    ColorPicker,
    Held<[u8; 4]>,
);

fn bytes(hsla: Hsla) -> [u8; 4] {
    let c = color(hsla);
    [c.r, c.g, c.b, c.a]
}

impl NativeElement for NativeColorWell {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        measured(window, cx, "ColorWell", (), (48., 32.), || {
            let button = Button::new()?;
            button.cast::<ContentControl>()?.SetContent(&swatch()?)?;
            button.cast()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(Well(live, chip, picker, held)) = place(&slot, cx, "ColorWell", |events, key| {
            let button = Button::new()?;
            let chip = swatch()?;
            button.cast::<ContentControl>()?.SetContent(&chip)?;
            let picker = ColorPicker::new()?;
            let flyout = Flyout::new()?;
            flyout.SetContent(&picker)?;
            button.SetFlyout(&flyout.cast::<FlyoutBase>()?)?;
            let held = Held::default();
            let (user, events, shown) = (held.clone(), events.clone(), chip.clone());
            let changed = picker.ColorChanged(move |_, args| {
                contain("pickers.ColorChanged", || {
                    let Some(new) = args.as_ref().and_then(|args| args.NewColor().ok()) else {
                        return;
                    };
                    let value = hsla(new);
                    report(
                        "well.chip",
                        brush(value).and_then(|b| shown.SetBackground(&b)),
                    );
                    if user.user(bytes(value)) {
                        user.sent(events.fire(key, &value));
                    }
                })
            })?;
            let (live, element) = Live::new(button, vec![changed])?;
            Ok((Well(live, chip, picker, held), element))
        }) else {
            return;
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.alpha, self.supports_alpha) {
            report("well.alpha", picker.SetIsAlphaEnabled(self.supports_alpha));
        }
        if held.write(bytes(self.color)) {
            report(
                "well.color",
                held.quiet(|| picker.SetColor(color(self.color))),
            );
            report(
                "well.chip",
                brush(self.color).and_then(|b| chip.SetBackground(&b)),
            );
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        live.sync_name(self.accessible_label.as_ref(), "");
        slot.on_event(
            pass::<Hsla>(),
            held.acking_dispatch(dispatch(self.on_change.take())),
        );
    }
}

fn swatch() -> Result<Border> {
    let chip = Border::new()?;
    let element: winui::bindings::FrameworkElement = chip.cast()?;
    element.SetWidth(24.)?;
    element.SetHeight(16.)?;
    chip.SetCornerRadius(CornerRadius {
        top_left: 4.,
        top_right: 4.,
        bottom_right: 4.,
        bottom_left: 4.,
    })?;
    Ok(chip)
}

crate::core::element::hosted_element!(NativeColorWell);

/// Local wall-clock ticks for a UTC instant and back, through the system's time zone rules.
mod local {
    use ::windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use ::windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        TzSpecificLocalTimeToSystemTime,
    };

    fn to_system(ticks: i64) -> Option<SYSTEMTIME> {
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut system = SYSTEMTIME::default();
        // SAFETY: both pointers are to live locals.
        unsafe { FileTimeToSystemTime(&file, &mut system) }.ok()?;
        Some(system)
    }

    fn to_ticks(system: &SYSTEMTIME) -> Option<i64> {
        let mut file = FILETIME::default();
        // SAFETY: both pointers are to live locals.
        unsafe { SystemTimeToFileTime(system, &mut file) }.ok()?;
        Some((i64::from(file.dwHighDateTime) << 32) | i64::from(file.dwLowDateTime))
    }

    pub(super) fn from_utc(utc: i64) -> i64 {
        (|| {
            let mut local = SYSTEMTIME::default();
            // SAFETY: a null zone means the current one; both pointers are to live locals.
            unsafe { SystemTimeToTzSpecificLocalTime(None, &to_system(utc)?, &mut local) }.ok()?;
            to_ticks(&local)
        })()
        .unwrap_or(utc)
    }

    pub(super) fn to_utc(local: i64) -> i64 {
        (|| {
            let mut utc = SYSTEMTIME::default();
            // SAFETY: as above.
            unsafe { TzSpecificLocalTimeToSystemTime(None, &to_system(local)?, &mut utc) }.ok()?;
            to_ticks(&utc)
        })()
        .unwrap_or(local)
    }
}

#[derive(Clone)]
struct DateLive {
    calendar: Option<CalendarDatePicker>,
    time: Option<TimePicker>,
    held: Held<i64>,
    enabled: Rc<std::cell::Cell<Option<bool>>>,
    name: Rc<std::cell::RefCell<Option<SharedString>>>,
    _events: Rc<Vec<EventRevoker>>,
}

impl DateLive {
    fn controls(&self) -> impl Iterator<Item = Control> {
        [
            self.calendar
                .as_ref()
                .and_then(|c| c.cast::<Control>().ok()),
            self.time.as_ref().and_then(|t| t.cast::<Control>().ok()),
        ]
        .into_iter()
        .flatten()
    }
}

fn has_date(elements: DateElements) -> bool {
    !matches!(elements, DateElements::Time | DateElements::TimeSeconds)
}

fn has_time(elements: DateElements) -> bool {
    !matches!(elements, DateElements::Date | DateElements::YearMonth)
}

fn date_root(
    elements: DateElements,
) -> Result<(UIElement, Option<CalendarDatePicker>, Option<TimePicker>)> {
    let calendar = has_date(elements)
        .then(CalendarDatePicker::new)
        .transpose()?;
    let time = has_time(elements).then(TimePicker::new).transpose()?;
    let root: UIElement = match (&calendar, &time) {
        (Some(calendar), Some(time)) => {
            let row = StackPanel::new()?;
            row.SetOrientation(Orientation::Horizontal)?;
            row.SetSpacing(8.)?;
            let children = row.cast::<winui::bindings::Panel>()?.Children()?;
            children.Append(calendar)?;
            children.Append(time)?;
            row.cast()?
        }
        (Some(calendar), None) => calendar.cast()?,
        (None, Some(time)) => time.cast()?,
        (None, None) => unreachable!("every DateElements value has a date or a time"),
    };
    Ok((root, calendar, time))
}

impl NativeElement for NativeDatePicker {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let elements = self.elements;
        let fallback = (
            if has_date(elements) && has_time(elements) {
                400.
            } else {
                200.
            },
            32.,
        );
        measured(window, cx, "DatePicker", elements as u8, fallback, || {
            Ok(date_root(elements)?.0)
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let elements = self.elements;
        // One class per element set, so the host rebuilds a picker that changes them.
        let class: &'static str = match (has_date(elements), has_time(elements)) {
            (true, true) => "DatePicker.both",
            (true, false) => "DatePicker.date",
            _ => "DatePicker.time",
        };
        let Some(live) = place(&slot, cx, class, |events, key| {
            let (root, calendar, time) = date_root(elements)?;
            let held: Held<i64> = Held::default();
            let mut revokers = Vec::new();
            // Each picker owns its half of the local instant; the other half is what is shown.
            let report_local = {
                let (held, events) = (held.clone(), events.clone());
                move |local: i64| {
                    let seconds = unix_from_ticks(local::to_utc(local));
                    if held.user(local) {
                        held.sent(events.fire(key, &seconds));
                    }
                }
            };
            if let Some(calendar) = &calendar {
                let (held, report_local) = (held.clone(), report_local.clone());
                revokers.push(calendar.DateChanged(move |_, args| {
                    contain("pickers.DateChanged", || {
                        let Some(day) = args.as_ref().and_then(|args| args.NewDate().ok()) else {
                            return;
                        };
                        let shown = held.shows(|shown| shown.copied()).unwrap_or(0);
                        let day = local::from_utc(day.universal_time);
                        report_local(join_day(day, split_day(shown).1));
                    })
                })?);
            }
            if let Some(time) = &time {
                let (held, report_local) = (held.clone(), report_local.clone());
                revokers.push(time.SelectedTimeChanged(move |_, args| {
                    contain("pickers.SelectedTimeChanged", || {
                        let Some(at) = args.as_ref().and_then(|args| args.NewTime().ok()) else {
                            return;
                        };
                        let shown = held.shows(|shown| shown.copied()).unwrap_or(0);
                        report_local(join_day(shown, at.duration.rem_euclid(TICKS_PER_DAY)));
                    })
                })?);
            }
            let live = DateLive {
                calendar,
                time,
                held,
                enabled: Rc::default(),
                name: Rc::default(),
                _events: Rc::new(revokers),
            };
            Ok((live, root))
        }) else {
            return;
        };
        let local = local::from_utc(ticks_from_unix(self.seconds));
        if live.held.write(local) {
            let result = live.held.quiet(|| -> Result<()> {
                if let Some(calendar) = &live.calendar {
                    calendar.SetDate(Some(DateTime {
                        universal_time: local::to_utc(local),
                    }))?;
                }
                if let Some(time) = &live.time {
                    time.SetSelectedTime(Some(TimeSpan {
                        duration: split_day(local).1,
                    }))?;
                }
                Ok(())
            });
            report("date.value", result);
        }
        if live.enabled.replace(Some(self.enabled)) != Some(self.enabled) {
            for control in live.controls() {
                report("date.enabled", control.SetIsEnabled(self.enabled));
            }
        }
        let name = accessible_name(self.accessible_label.as_ref()).unwrap_or_default();
        if changed(&mut live.name.borrow_mut(), name.clone()) {
            for control in live.controls() {
                report("date.name", AutomationProperties::SetName(&control, &name));
            }
        }
        slot.on_event(
            pass::<f64>(),
            live.held.acking_dispatch(dispatch(self.on_change.take())),
        );
    }
}

crate::core::element::hosted_element!(NativeDatePicker);

#[derive(Default)]
struct PathShadow {
    titles: Option<Vec<SharedString>>,
    enabled: Option<bool>,
}

#[derive(Clone)]
struct PathLive(
    Shared<BreadcrumbBar, PathShadow>,
    Rc<std::cell::RefCell<Vec<String>>>,
);

impl NativeElement for NativePathControl {
    type Host = WinHost;

    fn layout(&self, window: &mut Window, cx: &mut App) -> Style {
        let fitted = measured(window, cx, "BreadcrumbBar", (), (200., 32.), || {
            BreadcrumbBar::new()?.cast()
        });
        Style {
            size: size(relative(1.).into(), fitted.size.height),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, cx: &mut App) {
        let slot = super::snapped(slot, window);
        let Some(PathLive(live, targets)) = place(&slot, cx, "BreadcrumbBar", |events, key| {
            let bar = BreadcrumbBar::new()?;
            let targets: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
            let (events, clicked) = (events.clone(), targets.clone());
            let click = bar.ItemClicked(move |_, args| {
                contain("pickers.ItemClicked", || {
                    let Some(index) = args.as_ref().and_then(|args| args.Index().ok()) else {
                        return;
                    };
                    let target = usize::try_from(index)
                        .ok()
                        .and_then(|index| clicked.borrow().get(index).cloned());
                    if let Some(target) = target {
                        events.fire(key, &target);
                    }
                })
            })?;
            let (live, element) = Live::new(bar, vec![click])?;
            Ok((PathLive(live, targets), element))
        }) else {
            return;
        };
        let parts = components(&self.path);
        let (titles, paths): (Vec<SharedString>, Vec<String>) = match &self.titles {
            Some(titles) => (titles.clone(), vec![self.path.clone(); titles.len()]),
            None => parts
                .into_iter()
                .map(|(title, path)| (SharedString::from(title), path))
                .unzip(),
        };
        let shadow = &mut *live.shadow.borrow_mut();
        if changed(&mut shadow.titles, titles.clone()) || *targets.borrow() != paths {
            *targets.borrow_mut() = paths;
            let result = (|| -> Result<()> {
                let items: Vec<Option<IInspectable>> = titles
                    .iter()
                    .map(|title| text(title).map(Some))
                    .collect::<Result<_>>()?;
                let source = IVector::<IInspectable>::from(items);
                live.x.SetItemsSource(&source)
            })();
            report("path.items", result);
        }
        sync_enabled(&live.control, &mut shadow.enabled, self.enabled);
        slot.on_event(pass::<String>(), dispatch(self.on_click.take()));
    }
}

crate::core::element::hosted_element!(NativePathControl);
