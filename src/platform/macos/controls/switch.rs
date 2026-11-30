use gpui::{App, Style, Window};
use objc2::MainThreadOnly;
use objc2_app_kit::{NSBackingStoreType, NSSwitch, NSWindow, NSWindowStyleMask};
use objc2_foundation::NSRect;

use crate::controls::switch::*;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{
    CheckState, measured, place_control, sync_accessible_label, sync_control_size, sync_enabled,
};
use crate::platform::macos::host::{NativeHost, Slot, ValueKind, hosted_element};

impl NativeElement for NativeSwitch {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("NSSwitch", self.control_size, |mtm| {
            // Out of a window, a switch reports its regular size at every control size.
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    NSRect::ZERO,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    true,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            let switch = NSSwitch::new(mtm);
            switch.setControlSize(self.control_size.into());
            if let Some(content) = window.contentView() {
                content.addSubview(&switch);
            }
            switch.fittingSize()
        })
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let switch = place_control(&slot, NSSwitch::new);
        let wanted = CheckState::from(self.on).to_native();
        sync_control_size(&switch, self.control_size);
        if switch.state() != wanted {
            switch.setState(wanted);
        }
        sync_enabled(&switch, self.enabled);
        sync_accessible_label(&switch, self.accessible_label.as_ref(), "");
        slot.on_change(ValueKind::Bool, self.on_change.take());
    }
}

hosted_element!(NativeSwitch);
