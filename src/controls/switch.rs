use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::{ControlSize, NativeHandler, bool_handler};

pub fn native_switch(id: impl Into<ElementId>, on: bool) -> NativeSwitch {
    NativeSwitch {
        id: id.into(),
        accessible_label: None,
        on,
        enabled: true,
        control_size: ControlSize::default(),
        on_change: None,
        focusable: true,
    }
}

pub struct NativeSwitch {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) on: bool,
    pub(crate) enabled: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) on_change: Option<NativeHandler>,
    /// Off inside a row that takes the focus for it, as `AdwSwitchRow` does.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) focusable: bool,
}

impl NativeSwitch {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(bool_handler(handler));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }
}
