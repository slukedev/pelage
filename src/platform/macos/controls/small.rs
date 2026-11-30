use std::any::Any;
use std::rc::Rc;

use gpui::{App, Hsla, SharedString, Style, Window, px, relative, size};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSBackgroundStyle, NSColor, NSColorWell, NSColorWellStyle, NSDatePicker,
    NSDatePickerElementFlags, NSDatePickerStyle, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSLineBreakMode, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSPathControl, NSPathControlItem, NSPathStyle, NSStepper,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSDate, NSMutableAttributedString, NSRange, NSString, NSURL,
};

use crate::controls::small::*;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{
    fitting_size_of, measured, nsstring_is, place_control, sync_accessible_label, sync_enabled,
};
use crate::platform::macos::host::{
    NativeDispatch, NativeHost, NativeRead, Slot, ValueKind, hosted_element,
};
use crate::platform::macos::system::color::{from_nscolor, to_nscolor};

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
        measured("NSStepper", (), |mtm| NSStepper::new(mtm).fittingSize())
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let stepper = place_control(&slot, NSStepper::new);
        // Bounds before value: AppKit clamps `doubleValue` to the range currently set.
        if stepper.minValue() != self.min {
            stepper.setMinValue(self.min);
        }
        if stepper.maxValue() != self.max {
            stepper.setMaxValue(self.max);
        }
        if stepper.increment() != self.increment {
            stepper.setIncrement(self.increment);
        }
        if stepper.valueWraps() != self.wraps {
            stepper.setValueWraps(self.wraps);
        }
        if stepper.autorepeat() != self.autorepeat {
            stepper.setAutorepeat(self.autorepeat);
        }
        if stepper.doubleValue() != self.value {
            stepper.setDoubleValue(self.value);
        }
        sync_enabled(&stepper, self.enabled);
        sync_accessible_label(&stepper, self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Number, self.on_change.take());
    }
}

hosted_element!(NativeStepper);

impl ColorWellStyle {
    fn appkit(self) -> NSColorWellStyle {
        match self {
            Self::Swatch => NSColorWellStyle::Default,
            Self::Minimal => NSColorWellStyle::Minimal,
            Self::Expanded => NSColorWellStyle::Expanded,
        }
    }
}

impl NativeElement for NativeColorWell {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("NSColorWell", self.style as u8, |mtm| {
            NSColorWell::colorWellWithStyle(self.style.appkit(), mtm).fittingSize()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let style = self.style.appkit();
        let well = place_control(&slot, |mtm| NSColorWell::colorWellWithStyle(style, mtm));
        if well.colorWellStyle() != style {
            well.setColorWellStyle(style);
        }
        if well.supportsAlpha() != self.supports_alpha {
            well.setSupportsAlpha(self.supports_alpha);
        }
        // Diffed against the last push, not the live well: a stale write lands mid-drag.
        let target = self.color;
        window.with_element_state::<Hsla, _>(slot.id, |pushed, _| {
            if pushed != Some(target) && from_nscolor(&well.color()) != Some(target) {
                well.setColor(&to_nscolor(target));
            }
            ((), target)
        });
        sync_enabled(&well, self.enabled);
        sync_accessible_label(&well, self.accessible_label.as_ref(), "");
        let read: NativeRead = Rc::new(|sender: &AnyObject| {
            let color: Retained<NSColor> = unsafe { msg_send![sender, color] };
            Box::new(from_nscolor(&color)) as Box<dyn Any>
        });
        slot.on_event(read, forward_some(self.on_change.take()));
    }
}

hosted_element!(NativeColorWell);

impl DateElements {
    fn appkit(self) -> NSDatePickerElementFlags {
        let ymd = NSDatePickerElementFlags::YearMonthDay;
        let hm = NSDatePickerElementFlags::HourMinute;
        let hms = NSDatePickerElementFlags::HourMinuteSecond;
        match self {
            Self::Date => ymd,
            Self::YearMonth => NSDatePickerElementFlags::YearMonth,
            Self::Time => hm,
            Self::TimeSeconds => hms,
            Self::DateTime => ymd | hm,
            Self::DateTimeSeconds => ymd | hms,
        }
    }
}

impl NativeDatePicker {
    fn appkit_style(&self) -> NSDatePickerStyle {
        match self.style {
            DatePickerStyle::Stepper => NSDatePickerStyle::TextFieldAndStepper,
            DatePickerStyle::Graphical => NSDatePickerStyle::ClockAndCalendar,
            DatePickerStyle::Text => NSDatePickerStyle::TextField,
        }
    }
}

impl NativeElement for NativeDatePicker {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let inputs = (self.style as u8, self.elements as u8);
        measured("NSDatePicker", inputs, |mtm| {
            let picker = NSDatePicker::new(mtm);
            picker.setDatePickerStyle(self.appkit_style());
            picker.setDatePickerElements(self.elements.appkit());
            picker.fittingSize()
        })
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let picker = place_control(&slot, NSDatePicker::new);
        let appkit_style = self.appkit_style();
        if picker.datePickerStyle() != appkit_style {
            picker.setDatePickerStyle(appkit_style);
        }
        let elements = self.elements.appkit();
        if picker.datePickerElements() != elements {
            picker.setDatePickerElements(elements);
        }
        let target = self.seconds;
        window.with_element_state::<f64, _>(slot.id, |pushed, _| {
            if pushed != Some(target) && picker.dateValue().timeIntervalSince1970() != target {
                picker.setDateValue(&NSDate::dateWithTimeIntervalSince1970(target));
            }
            ((), target)
        });
        sync_enabled(&picker, self.enabled);
        sync_accessible_label(&picker, self.accessible_label.as_ref(), "");
        let read: NativeRead = Rc::new(|sender: &AnyObject| {
            let date: Retained<NSDate> = unsafe { msg_send![sender, dateValue] };
            Box::new(Some(date.timeIntervalSince1970())) as Box<dyn Any>
        });
        slot.on_event(read, forward_some(self.on_change.take()));
    }
}

hosted_element!(NativeDatePicker);

impl NativePathControl {
    fn appkit_style(&self) -> NSPathStyle {
        match self.style {
            PathStyle::Standard => NSPathStyle::Standard,
            PathStyle::PopUp => NSPathStyle::PopUp,
        }
    }
}

impl NativeElement for NativePathControl {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        let fitting = fitting_size_of("NSPathControl", self.style as u8, |mtm| {
            let control = NSPathControl::new(mtm);
            control.setPathStyle(self.appkit_style());
            // With no components the control fits 0x0 and never appears.
            control.setURL(Some(&NSURL::fileURLWithPath(&NSString::from_str("/"))));
            control.fittingSize()
        });
        Style {
            size: size(relative(1.).into(), px(fitting.height as f32).into()),
            ..Default::default()
        }
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let control = place_control(&slot, NSPathControl::new);
        let appkit_style = self.appkit_style();
        if control.pathStyle() != appkit_style {
            control.setPathStyle(appkit_style);
        }
        match &self.titles {
            Some(titles) => set_titles(&control, titles, &self.bold),
            None => {
                let current = control.URL().and_then(|url| url.path());
                if !current.is_some_and(|path| nsstring_is(&path, &self.path)) {
                    let path = NSString::from_str(&self.path);
                    control.setURL(Some(&NSURL::fileURLWithPath(&path)));
                }
            }
        }
        let background = if self.emphasized {
            NSBackgroundStyle::Emphasized
        } else {
            NSBackgroundStyle::Normal
        };
        if let Some(cell) = control.cell() {
            if cell.backgroundStyle() != background {
                cell.setBackgroundStyle(background);
            }
        }
        sync_enabled(&control, self.enabled);
        // Titled items carry no URL.
        let whole = self.titles.is_some().then(|| self.path.clone());
        // `clickedPathItem` is nil once the action returns, so it is read inside it.
        let read: NativeRead = Rc::new(move |sender: &AnyObject| {
            let item: Option<Retained<NSPathControlItem>> =
                unsafe { msg_send![sender, clickedPathItem] };
            let path = item
                .and_then(|item| item.URL())
                .and_then(|url| url.path())
                .map(|path| path.to_string())
                .or_else(|| whole.clone());
            Box::new(path) as Box<dyn Any>
        });
        slot.on_event(read, forward_some(self.on_click.take()));
    }
}

hosted_element!(NativePathControl);

fn set_titles(control: &NSPathControl, titles: &[SharedString], bold: &[usize]) {
    let size = control
        .font()
        .map_or_else(NSFont::systemFontSize, |font| font.pointSize());
    let (plain, heavy) = (
        NSFont::systemFontOfSize(size),
        NSFont::boldSystemFontOfSize(size),
    );
    let last = titles.len().saturating_sub(1);
    let wanted: Vec<Retained<NSAttributedString>> = titles
        .iter()
        .enumerate()
        .map(|(at, title)| {
            let marks = if at == last { bold } else { &[] };
            attributed(title, &plain, &heavy, marks)
        })
        .collect();
    let items = control.pathItems();
    let same = items.count() == wanted.len()
        && items
            .iter()
            .zip(&wanted)
            .all(|(item, title)| item.attributedTitle().isEqualToAttributedString(title));
    if same {
        return;
    }
    let items: Vec<Retained<NSPathControlItem>> = wanted
        .iter()
        .map(|title| {
            let item = NSPathControlItem::new();
            item.setAttributedTitle(title);
            item
        })
        .collect();
    control.setPathItems(&NSArray::from_retained_slice(&items));
}

fn attributed(
    text: &str,
    plain: &NSFont,
    heavy: &NSFont,
    bold: &[usize],
) -> Retained<NSAttributedString> {
    let string = NSMutableAttributedString::from_nsstring(&NSString::from_str(text));
    let whole = NSRange::new(0, string.length());
    // Without a colour the cell draws titles secondary; an emphasized cell still turns it white.
    let color = NSColor::labelColor();
    // Clipped, not truncated: a squeezed title fades into its chevron.
    let style = NSMutableParagraphStyle::new();
    style.setLineBreakMode(NSLineBreakMode::ByClipping);
    unsafe {
        string.addAttribute_value_range(NSFontAttributeName, plain, whole);
        string.addAttribute_value_range(NSForegroundColorAttributeName, &color, whole);
        string.addAttribute_value_range(NSParagraphStyleAttributeName, &style, whole);
    }
    // `bold` counts chars; attributed ranges count UTF-16 units.
    let mut unit = 0;
    for (at, ch) in text.chars().enumerate() {
        let len = ch.len_utf16();
        if bold.contains(&at) {
            let range = NSRange::new(unit, len);
            unsafe { string.addAttribute_value_range(NSFontAttributeName, heavy, range) };
        }
        unit += len;
    }
    Retained::into_super(string)
}
