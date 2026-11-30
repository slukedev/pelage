use gpui::{App, Pixels, Style, Window, px, relative, size};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::{
    NSLineBreakMode, NSTextAlignment, UIContentSizeCategoryAdjusting, UIEvent, UIFont, UILabel,
    UIResponder, UIView,
};

use crate::controls::label::*;
use crate::core::element::NativeElement;
use crate::core::theme::SystemColor;
use crate::platform::ios::controls::{fitting_size_of, nsstring_is};
use crate::platform::ios::host::{Layer, NativeHost, Slot, hosted_element};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::system::tokens::{ui_font, ui_system_color};
use crate::platform::ios::uikit::fitting_generation;

/// iOS numbers its alignments as UIKit does, which differs from AppKit past `Left`.
const CENTER: NSTextAlignment = NSTextAlignment(1);
const RIGHT: NSTextAlignment = NSTextAlignment(2);

impl From<LabelAlign> for NSTextAlignment {
    fn from(align: LabelAlign) -> Self {
        match align {
            LabelAlign::Natural => NSTextAlignment::Natural,
            LabelAlign::Left => NSTextAlignment::Left,
            LabelAlign::Center => CENTER,
            LabelAlign::Right => RIGHT,
        }
    }
}

impl NativeLabel {
    /// Body text by default; a fixed size still scales with Dynamic Type from the nearest style.
    fn font(&self) -> Retained<UIFont> {
        let weight = (self.weight != gpui::FontWeight::NORMAL).then_some(self.weight);
        ui_font(TextStyle::Body, self.font_size, weight, self.tabular)
    }

    fn size_key(&self) -> (Option<u32>, u32, bool) {
        (
            self.font_size.map(|size: Pixels| f32::from(size).to_bits()),
            self.weight.0.to_bits(),
            self.tabular,
        )
    }
}

impl NativeElement for NativeLabel {
    type Host = NativeHost;

    /// A label that wraps takes its container's width; one that does not is as wide as its
    /// text, so a row it sits in can hug it, and shrinks below that to truncate.
    fn layout(&self, _: &mut Window, _: &mut App) -> Style {
        if self.wraps {
            return Style {
                size: size(relative(1.).into(), relative(1.).into()),
                ..Default::default()
            };
        }
        let fitting = fitting_size_of("UILabel", (self.size_key(), &self.text), |mtm| {
            let probe = Label::new(mtm);
            // SAFETY: a plain setter on a label this function owns, on the main thread.
            unsafe { probe.setFont(Some(&self.font())) };
            probe.setText(Some(&NSString::from_str(if self.text.is_empty() {
                "Ag"
            } else {
                &self.text
            })));
            probe.sizeThatFits(CGSize::new(f64::MAX, f64::MAX))
        });
        let width = if self.text.is_empty() {
            0.
        } else {
            fitting.width.ceil() as f32
        };
        let mut style = Style {
            size: size(px(width).into(), px(fitting.height.ceil() as f32).into()),
            ..Default::default()
        };
        style.min_size.width = px(0.).into();
        style.max_size.width = relative(1.).into();
        style
    }

    fn paint(&mut self, slot: Slot, window: &mut Window, _: &mut App) {
        let label = slot.place(Layer::Above, |mtm, _| Label::new(mtm));
        if !label
            .text()
            .is_some_and(|text| nsstring_is(&text, &self.text))
        {
            label.setText(Some(&NSString::from_str(&self.text)));
        }
        let style = (
            self.size_key(),
            self.color,
            self.disabled,
            self.align as u8,
            self.wraps,
            self.truncates,
            fitting_generation(),
        );
        if !super::stale(window, &slot, &label, style) {
            return;
        }
        let color = if self.disabled {
            SystemColor::TertiaryLabel
        } else {
            self.color
        };
        // SAFETY: plain setters on the label this slot owns, on the main thread.
        unsafe {
            label.setFont(Some(&self.font()));
            label.setTextColor(Some(&ui_system_color(color)));
        }
        label.setTextAlignment(self.align.into());
        label.setNumberOfLines(if self.wraps { 0 } else { 1 });
        label.setLineBreakMode(match (self.wraps, self.truncates) {
            (true, _) => NSLineBreakMode::ByWordWrapping,
            (false, true) => NSLineBreakMode::ByTruncatingTail,
            (false, false) => NSLineBreakMode::ByClipping,
        });
    }
}

hosted_element!(NativeLabel);

define_class!(
    /// Text GPUI lays out: touches pass through it to whatever is beneath.
    #[unsafe(super(UILabel, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NGLabel"]
    struct Label;

    impl Label {
        #[unsafe(method(hitTest:withEvent:))]
        fn hit_test(&self, _point: CGPoint, _event: *mut UIEvent) -> *mut UIView {
            std::ptr::null_mut()
        }
    }
);

impl Label {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is UILabel's designated initializer.
        let this: Retained<Self> =
            unsafe { msg_send![Self::alloc(mtm), initWithFrame: CGRect::default()] };
        this.setAdjustsFontForContentSizeCategory(true);
        this
    }
}
