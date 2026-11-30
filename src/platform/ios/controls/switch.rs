use gpui::{App, Style, Window};
use objc2_ui_kit::{UIControlEvents, UISwitch};

use crate::controls::switch::*;
use crate::core::element::NativeElement;
use crate::platform::ios::controls::{
    measured, place_control, snap_origin, sync_accessible_label, sync_enabled,
};
use crate::platform::ios::host::{NativeHost, Slot, ValueKind, hosted_element};

/// UIKit draws one switch size; `control_size` is ignored, as Settings never shrinks one.
impl NativeElement for NativeSwitch {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("UISwitch", (), 0., |mtm| {
            // The size it draws at: iOS 26's intrinsic size is 2 pt narrower than its frame.
            let switch = UISwitch::new(mtm);
            switch.sizeToFit();
            switch.frame().size
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let switch = place_control(&slot, UIControlEvents::ValueChanged, UISwitch::new);
        if switch.isOn() != self.on {
            switch.setOn_animated(self.on, true);
        }
        sync_enabled(&switch, self.enabled);
        sync_accessible_label(&switch, self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Bool, self.on_change.take());
    }
}

hosted_element!(NativeSwitch);
