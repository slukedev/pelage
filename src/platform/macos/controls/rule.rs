use gpui::{App, Style, Window};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSBox, NSBoxType, NSResponder, NSTitlePosition, NSView};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect};

use crate::controls::rule::*;
use crate::core::element::NativeElement;
use crate::platform::macos::host::{Layer, NativeHost, Slot, full_size, hosted_element};
use crate::platform::macos::system::color::to_nscolor;

impl NativeElement for NativeRule {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        full_size()
    }

    fn paint(&mut self, slot: Slot, _: &mut Window, _: &mut App) {
        let rule = slot.place(Layer::Above, |mtm, _| Rule::new(mtm));
        let color = match self.tint {
            Some(tint) => to_nscolor(tint),
            None => self.color.ns_color(),
        };
        if rule.fillColor() != color {
            rule.setFillColor(&color);
        }
        if rule.cornerRadius() != self.corner_radius {
            rule.setCornerRadius(self.corner_radius);
        }
    }
}

hosted_element!(NativeRule);

define_class!(
    #[unsafe(super(NSBox, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGRule"]
    struct Rule;

    impl Rule {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }
);

impl Rule {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: NSRect::ZERO] };
        this.setBoxType(NSBoxType::Custom);
        this.setBorderWidth(0.);
        this.setTitlePosition(NSTitlePosition::NoTitle);
        this
    }
}
