use gpui::{App, ElementId, Length, Window, relative};

use crate::core::value::{ControlSize, NativeHandler, number_handler};

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum LevelStyle {
    #[default]
    Rating,
    ContinuousCapacity,
    DiscreteCapacity,
    Relevancy,
}

pub fn native_progress(id: impl Into<ElementId>, fraction: f64) -> NativeProgress {
    NativeProgress {
        id: id.into(),
        fraction,
        indeterminate: false,
        control_size: ControlSize::default(),
        width: relative(1.).into(),
    }
}

pub struct NativeProgress {
    pub(crate) id: ElementId,
    pub(crate) fraction: f64,
    pub(crate) indeterminate: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) width: Length,
}

impl NativeProgress {
    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }
}

pub fn native_spinner(id: impl Into<ElementId>) -> NativeSpinner {
    NativeSpinner {
        id: id.into(),
        control_size: ControlSize::default(),
    }
}

pub struct NativeSpinner {
    pub(crate) id: ElementId,
    pub(crate) control_size: ControlSize,
}

impl NativeSpinner {
    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }
}

pub fn native_level(id: impl Into<ElementId>, value: f64) -> NativeLevel {
    NativeLevel {
        id: id.into(),
        value,
        style: LevelStyle::Rating,
        min: 0.,
        max: 5.,
        warning: None,
        critical: None,
        editable: false,
        enabled: true,
        width: None,
        on_change: None,
    }
}

pub struct NativeLevel {
    pub(crate) id: ElementId,
    pub(crate) value: f64,
    pub(crate) style: LevelStyle,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) warning: Option<f64>,
    pub(crate) critical: Option<f64>,
    pub(crate) editable: bool,
    pub(crate) enabled: bool,
    pub(crate) width: Option<Length>,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeLevel {
    pub fn style(mut self, style: LevelStyle) -> Self {
        self.style = style;
        self
    }

    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn warning_value(mut self, warning: f64) -> Self {
        self.warning = Some(warning);
        self
    }

    pub fn critical_value(mut self, critical: f64) -> Self {
        self.critical = Some(critical);
        self
    }

    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(number_handler(handler));
        self
    }
}
