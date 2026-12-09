//! The clipboard and system state on iOS. Text, links and images go through GPUI; a sensitive
//! copy goes straight to `UIPasteboard` marked local only, so Universal Clipboard does not hand
//! it to the user's other devices. Reading happens only when the app asks, which on iOS is the
//! paste the user made. A phone has no tray or taskbar.

use gpui::{App, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use objc2_ui_kit::{UIPasteboard, UIPasteboardOptionLocalOnly};

use crate::core::system::{ClipboardContent, ClipboardWrite, SystemError, TaskbarProgress, Tray};
use crate::platform::apple::app_services::state;
use crate::system::{PlatformTray, StateUpdates, StateWatch, TrayEvents};

/// The uniform type identifier `UIPasteboard` keys plain text under.
const PLAIN_TEXT: &str = "public.utf8-plain-text";

pub(crate) fn write_clipboard(write: ClipboardWrite, cx: &App) -> Result<(), SystemError> {
    let sensitive = write.options().is_sensitive();
    match write.into_content() {
        ClipboardContent::Files(_) => Err(SystemError::Unsupported),
        ClipboardContent::Text(text) | ClipboardContent::Url(text) if sensitive => {
            let value = NSString::from_str(&text);
            let item: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
                &[&*NSString::from_str(PLAIN_TEXT)],
                &[AsRef::<AnyObject>::as_ref(&*value)],
            );
            let local = NSNumber::new_bool(true);
            // SAFETY: the extern static is a constant option key set by UIKit.
            let key: &NSString = unsafe { UIPasteboardOptionLocalOnly };
            let options: Retained<NSDictionary<NSString, AnyObject>> =
                NSDictionary::from_slices(&[key], &[AsRef::<AnyObject>::as_ref(&*local)]);
            // SAFETY: each item maps a type identifier to an NSString and the options map an
            // option key to an NSNumber, the types `setItems:options:` documents.
            unsafe {
                UIPasteboard::generalPasteboard()
                    .setItems_options(&NSArray::from_retained_slice(&[item]), &options);
            }
            Ok(())
        }
        content => crate::system::write_with_gpui(content, cx),
    }
}

/// `UIPasteboard.changeCount`, which moves on with every change and can be read without the
/// paste prompt.
pub(crate) fn clipboard_change_count() -> Result<u64, SystemError> {
    // SAFETY: a read of an integer property on the shared pasteboard object.
    let count = unsafe { UIPasteboard::generalPasteboard().changeCount() };
    Ok(count as u64)
}

pub(crate) fn show_tray(
    _: Tray,
    _: TrayEvents,
    _: &App,
) -> Task<Result<Box<dyn PlatformTray>, SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn set_taskbar_progress(
    _: TaskbarProgress,
    _: &Window,
    _: &App,
) -> Task<Result<(), SystemError>> {
    Task::ready(Err(SystemError::Unsupported))
}

pub(crate) fn watch_system_state(
    updates: StateUpdates,
    _: &App,
) -> Result<StateWatch, SystemError> {
    Ok(Box::new(state::watch(updates)))
}
