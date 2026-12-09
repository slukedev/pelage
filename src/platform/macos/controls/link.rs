//! A link is a borderless `NSButton` in the system link colour, with the pointing hand over it
//! and the link role for VoiceOver, as AppKit's own "Learn More" links are drawn.

use gpui::{App, Style, Window};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityLinkRole, NSButton, NSColor, NSControl, NSCursor, NSFont,
    NSResponder, NSView,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSRect, NSString};

use crate::controls::NativeLink;
use crate::core::element::NativeElement;
use crate::platform::macos::controls::{
    measured, nsstring_is, place_control, snap_origin, sync_accessible_label, sync_control_size,
    sync_enabled,
};
use crate::platform::macos::host::{ControlSize, NativeHost, Slot, ValueKind, hosted_element};

define_class!(
    #[unsafe(super(NSButton, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGLinkButton"]
    struct LinkButton;

    impl LinkButton {
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            if self.isEnabled() {
                self.addCursorRect_cursor(self.bounds(), &NSCursor::pointingHandCursor());
            }
        }
    }
);

impl LinkButton {
    fn new(mtm: MainThreadMarker, title: &str, size: ControlSize) -> Retained<Self> {
        let this = Self::alloc(mtm);
        // SAFETY: `initWithFrame:` is NSButton's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![this, initWithFrame: NSRect::ZERO] };
        this.setBordered(false);
        this.setTitle(&NSString::from_str(title));
        this.setContentTintColor(Some(&NSColor::linkColor()));
        this.setControlSize(size.into());
        this.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::systemFontSizeForControlSize(size.into()),
        )));
        // SAFETY: the role is one of AppKit's own constants, set on the main thread.
        unsafe { this.setAccessibilityRole(Some(NSAccessibilityLinkRole)) };
        this
    }
}

impl NativeElement for NativeLink {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        measured("NGLinkButton", (&self.title, self.control_size), |mtm| {
            LinkButton::new(mtm, &self.title, self.control_size).intrinsicContentSize()
        })
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let size = self.control_size;
        let button = place_control(&slot, |mtm| LinkButton::new(mtm, &self.title, size));
        if !nsstring_is(&button.title(), &self.title) {
            button.setTitle(&NSString::from_str(&self.title));
        }
        if button.controlSize() != size.into() {
            sync_control_size(&button, size);
            button.setFont(Some(&NSFont::systemFontOfSize(
                NSFont::systemFontSizeForControlSize(size.into()),
            )));
        }
        if button.isEnabled() != self.enabled {
            sync_enabled(&button, self.enabled);
            if let Some(window) = button.window() {
                window.invalidateCursorRectsForView(&button);
            }
        }
        sync_accessible_label(&button, self.accessible_label.as_ref(), &self.title);
        slot.on_change(ValueKind::None, self.activation());
    }
}

hosted_element!(NativeLink);
