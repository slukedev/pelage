//! iOS: alerts and action sheets as `UIAlertController`, toasts as a Liquid Glass capsule under
//! the Dynamic Island, and forms in Settings' inset-grouped style with UIKit controls.

mod alert;
mod form;
mod toast;

use gpui::{App, SharedString, Window};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIAccessibilityAnnouncementNotification, UIAccessibilityPostNotification};

pub(crate) use alert::{present_alert, present_settled, touched};
pub(crate) use form::{form_row_placement, in_form_row};
pub(crate) use toast::toast;

pub(crate) fn announce(text: &SharedString, _: &mut Window, _: &mut App) {
    let message = NSString::from_str(text);
    // SAFETY: UIKit's constant notification, posted with the string it documents.
    unsafe {
        UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, Some(&message));
    }
}
