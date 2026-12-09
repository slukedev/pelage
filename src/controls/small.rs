use std::rc::Rc;

use gpui::{App, ElementId, Hsla, SharedString, Window};

use crate::core::value::{NativeHandler, number_handler};

pub(crate) type Handler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// `min..=max` with a NaN bound replaced by `fallback`'s and inverted bounds swapped, so no
/// platform control is handed a range it rejects (Kotlin's `coerceIn` throws on one).
pub(crate) fn ordered_range(min: f64, max: f64, fallback: (f64, f64)) -> (f64, f64) {
    let min = if min.is_nan() { fallback.0 } else { min };
    let max = if max.is_nan() { fallback.1 } else { max };
    if min <= max { (min, max) } else { (max, min) }
}

pub fn native_stepper(id: impl Into<ElementId>, value: f64) -> NativeStepper {
    NativeStepper {
        id: id.into(),
        accessible_label: None,
        value,
        min: f64::MIN,
        max: f64::MAX,
        increment: 1.,
        wraps: false,
        autorepeat: true,
        enabled: true,
        on_change: None,
    }
}

pub struct NativeStepper {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) value: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) increment: f64,
    pub(crate) wraps: bool,
    pub(crate) autorepeat: bool,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeStepper {
    /// Whether the platform's stepper shows its own value: libadwaita's spin button and WinUI's
    /// `NumberBox` do, so pair a value label with the stepper only where this is `false`
    /// (macOS, iOS and Android, whose steppers are the two buttons alone).
    pub const SHOWS_VALUE: bool = cfg!(any(target_os = "linux", target_os = "windows"));

    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Inclusive; unbounded by default. Bounds given the wrong way round are swapped, and a NaN
    /// bound leaves that end unbounded.
    pub fn range(mut self, min: f64, max: f64) -> Self {
        (self.min, self.max) = ordered_range(min, max, (f64::MIN, f64::MAX));
        self
    }

    pub fn increment(mut self, increment: f64) -> Self {
        self.increment = increment;
        self
    }

    pub fn wraps(mut self, wraps: bool) -> Self {
        self.wraps = wraps;
        self
    }

    pub fn autorepeat(mut self, autorepeat: bool) -> Self {
        self.autorepeat = autorepeat;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(number_handler(handler));
        self
    }
}

/// `Swatch` opens the system colour panel; the other two open a popover picker.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum ColorWellStyle {
    #[default]
    Swatch,
    Minimal,
    Expanded,
}

pub fn native_color_well(id: impl Into<ElementId>, color: Hsla) -> NativeColorWell {
    NativeColorWell {
        id: id.into(),
        accessible_label: None,
        color,
        style: ColorWellStyle::default(),
        supports_alpha: true,
        enabled: true,
        on_change: None,
    }
}

pub struct NativeColorWell {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) color: Hsla,
    pub(crate) style: ColorWellStyle,
    pub(crate) supports_alpha: bool,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<Handler<Hsla>>,
}

impl NativeColorWell {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn style(mut self, style: ColorWellStyle) -> Self {
        self.style = style;
        self
    }

    pub fn supports_alpha(mut self, supports_alpha: bool) -> Self {
        self.supports_alpha = supports_alpha;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Fires continuously in the picker; skipped for a colour with no RGB representation.
    pub fn on_change(mut self, handler: impl Fn(&Hsla, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum DatePickerStyle {
    #[default]
    Stepper,
    /// The calendar grid and analog clock.
    Graphical,
    Text,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum DateElements {
    Date,
    YearMonth,
    Time,
    TimeSeconds,
    #[default]
    DateTime,
    DateTimeSeconds,
}

/// `seconds` is seconds since the Unix epoch, UTC.
pub fn native_date_picker(id: impl Into<ElementId>, seconds: f64) -> NativeDatePicker {
    NativeDatePicker {
        id: id.into(),
        accessible_label: None,
        seconds,
        style: DatePickerStyle::default(),
        elements: DateElements::default(),
        enabled: true,
        on_change: None,
    }
}

pub struct NativeDatePicker {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) seconds: f64,
    pub(crate) style: DatePickerStyle,
    pub(crate) elements: DateElements,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<Handler<f64>>,
}

impl NativeDatePicker {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn style(mut self, style: DatePickerStyle) -> Self {
        self.style = style;
        self
    }

    pub fn elements(mut self, elements: DateElements) -> Self {
        self.elements = elements;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum PathStyle {
    #[default]
    Standard,
    /// A popup showing the leaf, with the ancestors in its menu.
    PopUp,
}

/// Fills the width it is given and pins only its height.
pub fn native_path_control(id: impl Into<ElementId>, path: impl Into<String>) -> NativePathControl {
    NativePathControl {
        id: id.into(),
        path: path.into(),
        style: PathStyle::default(),
        enabled: true,
        titles: None,
        bold: Vec::new(),
        emphasized: false,
        on_click: None,
    }
}

pub struct NativePathControl {
    pub(crate) id: ElementId,
    pub(crate) path: String,
    pub(crate) style: PathStyle,
    pub(crate) enabled: bool,
    pub(crate) titles: Option<Vec<SharedString>>,
    pub(crate) bold: Vec<usize>,
    pub(crate) emphasized: bool,
    pub(crate) on_click: Option<Handler<String>>,
}

impl NativePathControl {
    /// These components in place of the path's own, without icons; a click reports the whole path.
    pub fn titles(mut self, titles: Vec<SharedString>) -> Self {
        self.titles = Some(titles);
        self
    }

    /// Characters of the last title, by index, drawn bold as a search match is.
    pub fn bold(mut self, chars: Vec<usize>) -> Self {
        self.bold = chars;
        self
    }

    /// For a selected row: titles and chevrons in the selected text colour.
    pub fn emphasized(mut self, emphasized: bool) -> Self {
        self.emphasized = emphasized;
        self
    }

    pub fn style(mut self, style: PathStyle) -> Self {
        self.style = style;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Not called for a click that landed on no component.
    pub fn on_click(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inverted_stepper_range_is_swapped() {
        let stepper = native_stepper("s", 0.).range(5., -3.);
        assert_eq!((stepper.min, stepper.max), (-3., 5.));
    }

    #[test]
    fn a_nan_stepper_bound_leaves_that_end_unbounded() {
        let stepper = native_stepper("s", 0.).range(f64::NAN, 4.);
        assert_eq!((stepper.min, stepper.max), (f64::MIN, 4.));
    }

    #[test]
    fn an_ordered_range_is_kept() {
        assert_eq!(ordered_range(1., 2., (0., 0.)), (1., 2.));
        assert_eq!(ordered_range(2., 2., (0., 0.)), (2., 2.));
    }
}
