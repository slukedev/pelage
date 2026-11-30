use std::any::Any;
use std::rc::Rc;

use gpui::{App, Hsla, Style, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{MainThreadMarker, NSDate, NSString};
use objc2_ui_kit::{
    UIButton, UIButtonConfiguration, UIButtonConfigurationIndicator, UIColorWell, UIControlEvents,
    UIDatePicker, UIDatePickerMode, UIDatePickerStyle, UILayoutFittingCompressedSize, UIMenu,
    UIStepper,
};

use crate::controls::small::*;
use crate::core::element::NativeElement;
use crate::core::menu::MenuEntry;
use crate::core::value::ControlSize;
use crate::core::value::hash_of;
use crate::platform::ios::controls::menu::menu_elements;
use crate::platform::ios::controls::{
    measured, nsstring_is, place_control, snap_origin, sync_accessible_label, sync_enabled,
};
use crate::platform::ios::host::{
    NativeDispatch, NativeHost, NativeRead, Slot, ValueKind, hosted_element,
};
use crate::platform::ios::plan::min_touch_height;
use crate::platform::ios::system::color::{from_uicolor, to_uicolor};

fn forward_some<T: 'static>(user: Option<Handler<T>>) -> Option<NativeDispatch> {
    user.map(|user| -> NativeDispatch {
        Rc::new(move |value: Box<dyn Any>, window, cx| {
            if let Ok(Some(value)) = value.downcast::<Option<T>>().map(|value| *value) {
                user(&value, window, cx);
            }
        })
    })
}

impl NativeElement for NativeStepper {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("UIStepper", (), 0., |mtm| {
            UIStepper::new(mtm).intrinsicContentSize()
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let stepper = place_control(&slot, UIControlEvents::ValueChanged, UIStepper::new);
        // Bounds before value: UIKit clamps `value` to the range currently set. UIKit refuses a
        // minimum that is not below the maximum.
        if self.min < self.max {
            if stepper.minimumValue() != self.min {
                stepper.setMinimumValue(self.min);
            }
            if stepper.maximumValue() != self.max {
                stepper.setMaximumValue(self.max);
            }
        }
        if self.increment > 0. && stepper.stepValue() != self.increment {
            stepper.setStepValue(self.increment);
        }
        if stepper.wraps() != self.wraps {
            stepper.setWraps(self.wraps);
        }
        if stepper.autorepeat() != self.autorepeat {
            stepper.setAutorepeat(self.autorepeat);
        }
        if stepper.value() != self.value {
            stepper.setValue(self.value);
        }
        sync_enabled(&stepper, self.enabled);
        sync_accessible_label(&stepper, self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Number, self.on_change.take());
    }
}

hosted_element!(NativeStepper);

/// A swatch that opens the system colour picker; every style draws as UIKit's one well.
impl NativeElement for NativeColorWell {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("UIColorWell", (), 0., |mtm| {
            UIColorWell::new(mtm).intrinsicContentSize()
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let well = place_control(&slot, UIControlEvents::ValueChanged, UIColorWell::new);
        if well.supportsAlpha() != self.supports_alpha {
            well.setSupportsAlpha(self.supports_alpha);
        }
        // Diffed against the last push, not the live well: a stale write lands mid-drag.
        let target = self.color;
        window.with_element_state::<Hsla, _>(slot.id, |pushed, _| {
            let shown = well.selectedColor().and_then(|color| from_uicolor(&color));
            if pushed != Some(target) && shown != Some(target) {
                well.setSelectedColor(Some(&to_uicolor(target)));
            }
            ((), target)
        });
        // The picker's title names what is being chosen.
        if let Some(label) = &self.accessible_label {
            if !well.title().is_some_and(|title| nsstring_is(&title, label)) {
                well.setTitle(Some(&NSString::from_str(label)));
            }
        }
        sync_enabled(&well, self.enabled);
        sync_accessible_label(&well, self.accessible_label.as_ref(), "");
        let read: NativeRead = Rc::new(|sender: &AnyObject| {
            let color = sender
                .downcast_ref::<UIColorWell>()
                .and_then(UIColorWell::selectedColor)
                .and_then(|color| from_uicolor(&color));
            Box::new(color) as Box<dyn Any>
        });
        slot.on_event(read, forward_some(self.on_change.take()));
    }
}

hosted_element!(NativeColorWell);

impl DateElements {
    /// iOS has no seconds field, and month-and-year only on wheels: those show the nearest.
    fn mode(self) -> UIDatePickerMode {
        match self {
            Self::Date | Self::YearMonth => UIDatePickerMode::Date,
            Self::Time | Self::TimeSeconds => UIDatePickerMode::Time,
            Self::DateTime | Self::DateTimeSeconds => UIDatePickerMode::DateAndTime,
        }
    }
}

impl NativeDatePicker {
    /// Compact, the button that opens a calendar or a time wheel, is the inline default;
    /// `Graphical` is the calendar in place.
    fn uikit_style(&self) -> UIDatePickerStyle {
        match self.style {
            DatePickerStyle::Graphical => UIDatePickerStyle::Inline,
            DatePickerStyle::Stepper | DatePickerStyle::Text => UIDatePickerStyle::Compact,
        }
    }

    fn picker(&self, mtm: MainThreadMarker) -> Retained<UIDatePicker> {
        let picker = UIDatePicker::new(mtm);
        picker.setPreferredDatePickerStyle(self.uikit_style());
        picker.setDatePickerMode(self.elements.mode());
        picker
    }
}

impl NativeElement for NativeDatePicker {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (self.style as u8, self.elements as u8);
        // A compact picker has no intrinsic width: Auto Layout's smallest size is its own.
        measured("UIDatePicker", inputs, 0., |mtm| {
            // SAFETY: UIKit's constant fitting size, set before any code runs.
            self.picker(mtm)
                .systemLayoutSizeFittingSize(unsafe { UILayoutFittingCompressedSize })
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let picker = place_control(&slot, UIControlEvents::ValueChanged, |mtm| self.picker(mtm));
        let style = self.uikit_style();
        if picker.preferredDatePickerStyle() != style {
            picker.setPreferredDatePickerStyle(style);
        }
        let mode = self.elements.mode();
        if picker.datePickerMode() != mode {
            picker.setDatePickerMode(mode);
        }
        let target = self.seconds;
        window.with_element_state::<f64, _>(slot.id, |pushed, _| {
            if pushed != Some(target) && picker.date().timeIntervalSince1970() != target {
                picker.setDate_animated(&NSDate::dateWithTimeIntervalSince1970(target), false);
            }
            ((), target)
        });
        sync_enabled(&picker, self.enabled);
        sync_accessible_label(&picker, self.accessible_label.as_ref(), "");
        let read: NativeRead = Rc::new(|sender: &AnyObject| {
            let seconds = sender
                .downcast_ref::<UIDatePicker>()
                .map(|picker| picker.date().timeIntervalSince1970());
            Box::new(seconds) as Box<dyn Any>
        });
        slot.on_event(read, forward_some(self.on_change.take()));
    }
}

hosted_element!(NativeDatePicker);

impl NativePathControl {
    /// The components from the leaf up, each with the path it stands for.
    fn components(&self) -> Vec<(String, String)> {
        if let Some(titles) = &self.titles {
            return titles
                .iter()
                .rev()
                .map(|title| (title.to_string(), self.path.clone()))
                .collect();
        }
        let mut parts = Vec::new();
        let mut path = std::path::Path::new(&self.path);
        loop {
            let name = path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            if !name.is_empty() {
                parts.push((name, path.to_string_lossy().into_owned()));
            }
            match path.parent() {
                Some(parent) if parent != path => path = parent,
                _ => break,
            }
        }
        parts
    }

    fn configuration(&self, mtm: MainThreadMarker, leaf: &str) -> Retained<UIButtonConfiguration> {
        let configuration = UIButtonConfiguration::plainButtonConfiguration(mtm);
        configuration.setTitle(Some(&NSString::from_str(leaf)));
        configuration.setIndicator(UIButtonConfigurationIndicator::Popup);
        configuration
    }
}

/// iOS has no path control: the leaf on a button whose menu lists it and its ancestors, as
/// Files shows a folder's path from its title. Picking one reports its path.
impl NativeElement for NativePathControl {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let leaf = self
            .components()
            .first()
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let mut style = measured(
            "UIButton.path",
            &leaf,
            min_touch_height(ControlSize::Regular),
            |mtm| {
                UIButton::buttonWithConfiguration_primaryAction(
                    &self.configuration(mtm, &leaf),
                    None,
                )
                .intrinsicContentSize()
            },
        );
        style.size.width = gpui::relative(1.).into();
        style
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let components = self.components();
        let leaf = components
            .first()
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let button = slot.place(crate::core::value::Layer::Above, |mtm, _| {
            let button = UIButton::buttonWithConfiguration_primaryAction(
                &self.configuration(mtm, &leaf),
                None,
            );
            button.setShowsMenuAsPrimaryAction(true);
            button
        });
        if super::stale(window, &slot, &button, hash_of(&components)) {
            let mtm = MainThreadMarker::from(&*button);
            button.setConfiguration(Some(&self.configuration(mtm, &leaf)));
            let entries: Vec<MenuEntry> = components
                .iter()
                .map(|(name, _)| MenuEntry::item(name.clone()).symbol("folder"))
                .collect();
            let paths: Rc<[String]> = components.into_iter().map(|(_, path)| path).collect();
            let send = slot.host.with_target(|target| target.sender(slot.key));
            let pick: Rc<dyn Fn(usize)> = Rc::new(move |index| {
                send(Box::new(paths.get(index).cloned()) as Box<dyn Any>);
            });
            let children = menu_elements(mtm, &entries, 0, &pick);
            button.setMenu(Some(&UIMenu::menuWithChildren(&children, mtm)));
        }
        sync_enabled(&button, self.enabled);
        let read: NativeRead = Rc::new(|_| Box::new(()));
        slot.on_event(read, forward_some(self.on_click.take()));
    }
}

hosted_element!(NativePathControl);
