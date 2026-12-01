//! The small value controls Android has no single widget for, built from Material parts:
//! `native_stepper` (a connected remove and add pair that repeats while held),
//! `native_color_well` (a swatch opening a colour sheet), `native_date_picker` (a field-like
//! button opening Material's date and time pickers, or the inline calendar) and
//! `native_path_control` (a text button showing the leaf, its menu the ancestors).

use std::rc::Rc;

use gpui::Hsla;

use crate::controls::small::{
    ColorWellStyle, DateElements, DatePickerStyle, NativeColorWell, NativeDatePicker,
    NativePathControl, NativeStepper,
};
use crate::platform::android::batch::{Prop, argb, hsla_from_argb};
use crate::platform::android::controls::write_label;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeRead, Props};

pub(crate) fn write_stepper(stepper: &NativeStepper, name: Option<&str>, props: &mut Props<'_>) {
    props
        .f64_range(Prop::Range, stepper.min, stepper.max)
        .f64(Prop::Value, stepper.value)
        .f64(Prop::Increment, stepper.increment)
        .bool(Prop::Wraps, stepper.wraps)
        .bool(Prop::Autorepeat, stepper.autorepeat)
        .bool(Prop::Enabled, stepper.enabled);
    write_label(props, name);
}

/// Kotlin's `ColorWellStyle` mirrors these.
pub(crate) fn well_style(style: ColorWellStyle) -> i32 {
    match style {
        ColorWellStyle::Swatch => 0,
        ColorWellStyle::Minimal => 1,
        ColorWellStyle::Expanded => 2,
    }
}

pub(crate) fn write_color_well(well: &NativeColorWell, name: Option<&str>, props: &mut Props<'_>) {
    props
        .argb(Prop::Color, argb(well.color))
        .i32(Prop::Style, well_style(well.style))
        .bool(Prop::SupportsAlpha, well.supports_alpha)
        .bool(Prop::Enabled, well.enabled);
    write_label(props, name);
}

/// A picked colour as the `Hsla` the handler takes.
pub(crate) fn color_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| match event.payload {
        EventPayload::Color(argb) => Box::new(hsla_from_argb(argb)),
        _ => Box::new(()),
    })
}

/// Kotlin's `DateStyle` and `DateElements` mirror these.
pub(crate) fn date_style(style: DatePickerStyle) -> i32 {
    match style {
        DatePickerStyle::Stepper => 0,
        DatePickerStyle::Graphical => 1,
        DatePickerStyle::Text => 2,
    }
}

/// Material's pickers have no seconds: the seconds variants show hours and minutes.
pub(crate) fn date_elements(elements: DateElements) -> i32 {
    match elements {
        DateElements::Date => 0,
        DateElements::YearMonth => 1,
        DateElements::Time | DateElements::TimeSeconds => 2,
        DateElements::DateTime | DateElements::DateTimeSeconds => 3,
    }
}

pub(crate) fn write_date_picker(
    picker: &NativeDatePicker,
    name: Option<&str>,
    props: &mut Props<'_>,
) {
    props
        .f64(Prop::Value, picker.seconds)
        .i32(Prop::Style, date_style(picker.style))
        .i32(Prop::DateElements, date_elements(picker.elements))
        .bool(Prop::Enabled, picker.enabled);
    write_label(props, name);
}

/// A number event as the `f64` a date handler takes.
pub(crate) fn number_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| match event.payload {
        EventPayload::Number(value) => Box::new(value),
        _ => Box::new(()),
    })
}

/// The path's components, leaf first, each with the path up to it: what the menu lists and a
/// pick reports. Titles stand in for the names and all report the whole path.
pub(crate) fn path_components(control: &NativePathControl) -> Vec<(String, String)> {
    let path = control.path.trim_end_matches('/');
    let mut components = Vec::new();
    let mut end = path.len();
    while end > 0 {
        let prefix = &path[..end];
        let name = prefix.rsplit('/').next().unwrap_or(prefix);
        if !name.is_empty() {
            components.push((name.to_owned(), prefix.to_owned()));
        }
        end = prefix.rfind('/').unwrap_or(0);
    }
    if path.starts_with('/') || path.is_empty() {
        components.push(("/".to_owned(), "/".to_owned()));
    }
    match &control.titles {
        // Titles report the whole path, whichever is picked.
        Some(titles) => titles
            .iter()
            .rev()
            .map(|title| (title.to_string(), control.path.clone()))
            .collect(),
        None => components,
    }
}

/// `style` picks nothing on Android: both styles are the leaf with its ancestors in a menu.
/// `bold` is drawn as the whole leaf in bold, the closest a button title gets.
pub(crate) fn write_path_control(control: &NativePathControl, props: &mut Props<'_>) {
    let components = path_components(control);
    let titles: Vec<&str> = components.iter().map(|(title, _)| title.as_str()).collect();
    props
        .strs(Prop::Titles, &titles)
        .bool(
            Prop::Emphasized,
            control.emphasized || !control.bold.is_empty(),
        )
        .bool(Prop::Enabled, control.enabled);
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::core::a11y::accessible_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::core::value::NativeDispatch;
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::{fields, filling};
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    impl NativeElement for NativeStepper {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::Stepper, &[], (98., 48.))
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Stepper);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write_stepper(self, name.as_deref(), props));
            slot.on_change(ValueKind::Number, self.on_change.take());
        }
    }

    hosted_element!(NativeStepper);

    impl NativeElement for NativeColorWell {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let style = well_style(self.style).to_string();
            measured(window, Kind::ColorWell, &fields(&[&style]), (48., 48.))
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::ColorWell);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write_color_well(self, name.as_deref(), props));
            let handler = self.on_change.take().map(|handler| -> NativeDispatch {
                Rc::new(move |value, window, cx| {
                    if let Ok(color) = value.downcast::<Hsla>() {
                        handler(&color, window, cx);
                    }
                })
            });
            slot.on_event(color_read(), handler);
        }
    }

    hosted_element!(NativeColorWell);

    impl NativeElement for NativeDatePicker {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let style = date_style(self.style).to_string();
            let elements = date_elements(self.elements).to_string();
            measured(
                window,
                Kind::DatePicker,
                &fields(&[&style, &elements]),
                (160., 56.),
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::DatePicker);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host.props(node, |props| {
                write_date_picker(self, name.as_deref(), props)
            });
            let handler = self.on_change.take().map(|handler| -> NativeDispatch {
                Rc::new(move |value, window, cx| {
                    if let Ok(seconds) = value.downcast::<f64>() {
                        handler(&seconds, window, cx);
                    }
                })
            });
            slot.on_event(number_read(), handler);
        }
    }

    hosted_element!(NativeDatePicker);

    impl NativeElement for NativePathControl {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let leaf = path_components(self)
                .into_iter()
                .next()
                .map(|(title, _)| title)
                .unwrap_or_default();
            filling(
                measured(window, Kind::PathControl, &fields(&[&leaf]), (120., 48.)),
                None,
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::PathControl);
            slot.host
                .props(node, |props| write_path_control(self, props));
            let paths: Vec<String> = path_components(self)
                .into_iter()
                .map(|(_, path)| path)
                .collect();
            let handler = self.on_click.take().map(|handler| -> NativeDispatch {
                Rc::new(move |value, window, cx| {
                    if let Ok(index) = value.downcast::<usize>() {
                        if let Some(path) = paths.get(*index) {
                            handler(path, window, cx);
                        }
                    }
                })
            });
            let read: NativeRead = Rc::new(|event: &NativeEvent| match event.payload {
                EventPayload::MenuPick(index) => Box::new(index as usize),
                _ => Box::new(()),
            });
            slot.on_event(read, handler);
        }
    }

    hosted_element!(NativePathControl);
}
