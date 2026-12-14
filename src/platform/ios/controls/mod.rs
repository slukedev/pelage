mod button;
mod image;
mod label;
pub(crate) mod menu;
mod progress;
mod rule;
mod scroller;
mod slider;
mod small;
mod switch;
mod tabs;
mod text_field;
mod text_view;
mod toggles;

use std::ffi::CStr;
use std::hash::Hash;

use gpui::{Length, SharedString, Style, px, relative, size};
use objc2::Message;
use objc2::rc::Retained;
use objc2_core_foundation::CGSize;
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIControl, UIControlEvents, UIImage, UIImageSymbolConfiguration,
    UIImageSymbolScale, UIView,
};

pub(crate) use crate::controls::with_width;
use crate::core::a11y::titled_name;
pub(crate) use crate::core::element::snap_origin;
pub(crate) use crate::core::value::hash_of;
use crate::platform::ios::host::{Layer, Slot, wire};
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::system::tokens::text_style;
use crate::platform::ios::uikit::fitting_size_keyed;

fn axis(reported: f64) -> Length {
    if reported > 0. {
        px(reported as f32).into()
    } else {
        relative(1.).into()
    }
}

fn fitting_size_of(
    class: &'static str,
    inputs: impl Hash,
    measure: impl FnOnce(MainThreadMarker) -> CGSize,
) -> CGSize {
    fitting_size_keyed(class, hash_of(inputs), measure)
}

/// The control's own size, at least `min_height` tall so it is easy to touch.
fn measured(
    class: &'static str,
    inputs: impl Hash,
    min_height: f32,
    measure: impl FnOnce(MainThreadMarker) -> CGSize,
) -> Style {
    let fitting = fitting_size_of(class, inputs, measure);
    let height = if fitting.height > 0. {
        px((fitting.height as f32).max(min_height)).into()
    } else {
        relative(1.).into()
    };
    Style {
        size: size(axis(fitting.width), height),
        ..Default::default()
    }
}

fn place_control<V>(
    slot: &Slot,
    events: UIControlEvents,
    new: impl FnOnce(MainThreadMarker) -> Retained<V>,
) -> Retained<V>
where
    V: Message + AsRef<UIView> + AsRef<UIControl> + 'static,
{
    slot.place(Layer::Above, |mtm, target| {
        let control = new(mtm);
        let wired: &UIControl = (*control).as_ref();
        wire(wired, target, slot.key, events);
        control
    })
}

fn sync_enabled(control: &UIControl, enabled: bool) {
    if control.isEnabled() != enabled {
        control.setEnabled(enabled);
    }
}

/// The app's name, else its form row's for a control without a `title`; with neither, UIKit
/// derives one, as it does from a title.
fn sync_accessible_label(view: &UIView, own: Option<&SharedString>, title: &str) {
    // Reading a view's label is costly once VoiceOver's machinery is loaded: what was last
    // written is remembered here instead.
    let wanted_hash = hash_of((own, title));
    let address = std::ptr::from_ref(view) as usize;
    let written = LABELS.with_borrow(|labels| {
        labels.get(&address).is_some_and(|(held, hash)| {
            *hash == wanted_hash && held.load().is_some_and(|held| std::ptr::eq(&*held, view))
        })
    });
    if written {
        return;
    }
    write_accessible_label(view, own, title);
    LABELS.with_borrow_mut(|labels| {
        if labels.len() >= LABELS_PRUNE_AT {
            labels.retain(|_, (held, _)| held.load().is_some());
        }
        labels.insert(address, (objc2::rc::Weak::from(view), wanted_hash));
    });
}

thread_local! {
    /// The label each view was last given, as a hash of its inputs.
    static LABELS: std::cell::RefCell<std::collections::HashMap<usize, (objc2::rc::Weak<UIView>, u64)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

const LABELS_PRUNE_AT: usize = 512;

fn write_accessible_label(view: &UIView, own: Option<&SharedString>, title: &str) {
    let mtm = MainThreadMarker::from(view);
    let current = view.accessibilityLabel(mtm);
    let Some(wanted) = titled_name(own, title) else {
        if current.is_some_and(|current| !nsstring_is(&current, title)) {
            view.setAccessibilityLabel(None, mtm);
        }
        return;
    };
    if !current.is_some_and(|current| nsstring_is(&current, &wanted)) {
        view.setAccessibilityLabel(Some(&NSString::from_str(&wanted)), mtm);
    }
}

fn nsstring_is(text: &NSString, want: &str) -> bool {
    let ptr = text.UTF8String();
    if ptr.is_null() {
        return want.is_empty();
    }
    // SAFETY: `UTF8String` is NUL-terminated and lives as long as `text`, which outlives this.
    unsafe { CStr::from_ptr(ptr) }.to_bytes() == want.as_bytes()
}

/// An SF Symbol drawn at the text style's size and weight, so it scales with Dynamic Type.
pub(crate) fn symbol_image(name: &str, style: TextStyle) -> Option<Retained<UIImage>> {
    let configuration = UIImageSymbolConfiguration::configurationWithTextStyle_scale(
        text_style(style),
        UIImageSymbolScale::Medium,
    );
    UIImage::systemImageNamed_withConfiguration(&NSString::from_str(name), Some(&configuration))
}

/// Whether `view` shows other `inputs` than it was last given, recording these: a write that
/// changes nothing still makes UIKit lay the view out again.
fn stale(window: &mut gpui::Window, slot: &Slot, view: &UIView, inputs: impl Hash) -> bool {
    let wanted = (std::ptr::from_ref(view) as usize, hash_of(inputs));
    window.with_element_state::<(usize, u64), _>(slot.id, |held, _| (held != Some(wanted), wanted))
}
