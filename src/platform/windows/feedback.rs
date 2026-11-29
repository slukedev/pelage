//! Alerts, toasts and forms; for now the interim GPUI realization.

use gpui::{AnyElement, App, Window, px};

use crate::controls::form::NativeForm;
use crate::core::element::ComposedElement;
pub(crate) use crate::platform::interim::{announce, present_alert, toast};

impl ComposedElement for NativeForm {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        crate::platform::interim::form(self, px(1000.), window, cx)
    }
}
