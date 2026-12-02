use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::{ControlSize, NativeHandler, number_handler};

pub fn native_slider(id: impl Into<ElementId>, value: f64) -> NativeSlider {
    NativeSlider {
        id: id.into(),
        accessible_label: None,
        value,
        min: 0.,
        max: 1.,
        ticks: 0,
        snap_to_ticks: false,
        vertical: false,
        control_size: ControlSize::default(),
        enabled: true,
        on_change: None,
    }
}

pub struct NativeSlider {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) value: f64,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) ticks: usize,
    pub(crate) snap_to_ticks: bool,
    pub(crate) vertical: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeSlider {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Inclusive; 0 to 1 by default. Bounds given the wrong way round are swapped, and a NaN
    /// bound keeps that end's default.
    pub fn range(mut self, min: f64, max: f64) -> Self {
        (self.min, self.max) = super::small::ordered_range(min, max, (0., 1.));
        self
    }

    pub fn ticks(mut self, count: usize) -> Self {
        self.ticks = count;
        self
    }

    pub fn snap_to_ticks(mut self, snap: bool) -> Self {
        self.snap_to_ticks = snap;
        self
    }

    pub fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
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
