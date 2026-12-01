//! Android: alerts as Material's `AlertDialog`, toasts as its `Snackbar`, and forms as a hosted
//! `LazyColumn` of segmented list items, each a node in the control layer's batch.

pub(crate) mod alert;
mod form;
mod toast;

use gpui::{App, SharedString, Window};

pub(crate) use alert::present_alert;
pub(crate) use toast::{toast, toast_timeout};

/// Speaks a toast's title: the control layer is hidden from TalkBack until the accessibility
/// mirror lands, so the snackbar's own live region would not be heard.
pub(crate) fn announce(text: &SharedString, window: &mut Window, _: &mut App) {
    if let Some(native) = gpui_android::NativeWindow::for_window(window.window_handle()) {
        native.announce(text);
    }
}
