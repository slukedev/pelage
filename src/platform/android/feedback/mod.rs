//! Android: alerts, toasts and forms until the Material layer lands. Alerts are GPUI's own
//! prompt, toasts a snackbar drawn by GPUI at the bottom above the system bars and keyboard, and
//! forms grouped lists drawn by GPUI. M4 replaces each with its Compose counterpart
//! (`AlertDialog`, `Snackbar`, a `LazyColumn` of `ListItem`s).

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
