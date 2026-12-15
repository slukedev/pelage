//! Alerts, toasts and forms as libadwaita 1.9 draws them: `AdwAlertDialog`, `AdwToast` and
//! `AdwPreferencesGroup` boxed lists.

mod alert;
pub(crate) mod form;
pub(crate) mod sheet;
mod toast;

pub(crate) use alert::{alert_layer, present_alert};
pub(crate) use form::clamp_width;
pub(crate) use toast::{announce, toast};
