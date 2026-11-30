use gpui::{App, Style, Window};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{MainThreadMarker, NSObject};
use objc2_ui_kit::{UIEvent, UIResponder, UIView};

use crate::controls::rule::*;
use crate::core::element::NativeElement;
use crate::platform::ios::host::{Layer, NativeHost, Slot, full_size, hosted_element};
use crate::platform::ios::system::color::to_uicolor;
use crate::platform::ios::system::tokens::ui_system_color;

/// A filled view in the separator colour: give it a hairline's height for a rule.
impl NativeElement for NativeRule {
    type Host = NativeHost;

    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        full_size()
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let rule = slot.place(Layer::Above, |mtm, _| Rule::new(mtm));
        let color = match self.tint {
            Some(tint) => to_uicolor(tint),
            None => ui_system_color(self.color),
        };
        if super::stale(
            window,
            &slot,
            &rule,
            (
                self.color,
                self.tint.map(|t| [t.h, t.s, t.l, t.a].map(f32::to_bits)),
            ),
        ) {
            rule.setBackgroundColor(Some(&color));
        }
        let layer = rule.layer();
        if layer.cornerRadius() != self.corner_radius {
            layer.setCornerRadius(self.corner_radius);
        }
    }
}

hosted_element!(NativeRule);

define_class!(
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGRule"]
    struct Rule;

    impl Rule {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

impl Rule {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UIView's designated initializer.
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: CGRect::default()] }
    }
}
