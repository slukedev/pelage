//! Android: alerts, toasts and forms until the Material layer lands. Alerts are GPUI's own
//! prompt, toasts a snackbar drawn by GPUI at the bottom above the system bars and keyboard, and
//! forms grouped lists drawn by GPUI. M4 replaces each with its Compose counterpart
//! (`AlertDialog`, `Snackbar`, a `LazyColumn` of `ListItem`s).

mod form;
mod toast;

use gpui::{App, SharedString, Window};

pub(crate) use crate::platform::interim::present_alert;
pub(crate) use toast::toast;

// TODO(android-m4): announce through the control layer's semantics (a polite live region).
pub(crate) fn announce(_: &SharedString, _: &mut Window, _: &mut App) {}
