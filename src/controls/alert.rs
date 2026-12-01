use gpui::{App, SharedString, Task, Window};

use crate::core::alert::{AlertKeys, chosen};
pub use crate::core::alert::{AlertRole, AlertStyle};
use crate::platform::feedback;

/// A short question the window waits on. Title it with the question, name each button by its
/// action, and keep the message to what the title cannot say.
///
/// - macOS: `NSAlert` as a sheet on the window.
/// - Windows: a WinUI `ContentDialog` over the window's content.
/// - Linux: an `AdwAlertDialog` drawn over the window.
/// - Android: Material 3's `AlertDialog`, the dismissive button left of the confirming one;
///   Back and a tap outside choose the `Cancel` button, and alerts wait their turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub(crate) title: SharedString,
    pub(crate) message: Option<SharedString>,
    pub(crate) buttons: Vec<(SharedString, AlertRole)>,
    pub(crate) style: AlertStyle,
}

impl Alert {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            message: None,
            buttons: Vec::new(),
            style: AlertStyle::default(),
        }
    }

    pub fn message(mut self, text: impl Into<SharedString>) -> Self {
        self.message = Some(text.into());
        self
    }

    /// Buttons keep the order they are added in; each platform lays them out its own way.
    pub fn button(mut self, label: impl Into<SharedString>, role: AlertRole) -> Self {
        self.buttons.push((label.into(), role));
        self
    }

    pub fn style(mut self, style: AlertStyle) -> Self {
        self.style = style;
        self
    }

    /// The buttons to show: a lone OK when none were added.
    pub(crate) fn resolved_buttons(&self) -> Vec<(SharedString, AlertRole)> {
        if self.buttons.is_empty() {
            return vec![("OK".into(), AlertRole::Default)];
        }
        self.buttons.clone()
    }

    pub(crate) fn keys(&self) -> AlertKeys {
        AlertKeys::of(self.resolved_buttons().iter().map(|(_, role)| *role))
    }
}

/// Shows `alert` and resolves to the index of the chosen button, counted in the order the buttons
/// were added (0 for the lone OK), or `None` when it is dismissed without one, as when Escape
/// closes an alert that has no `Cancel` button. The window keeps drawing while it is up.
///
/// Dropping the task discards the answer only: the alert stays up and closes as it would, by a
/// button, Escape or its window closing.
pub fn present_alert(alert: Alert, window: &mut Window, cx: &mut App) -> Task<Option<usize>> {
    let buttons = alert.resolved_buttons().len();
    let answer = feedback::present_alert(alert, window, cx);
    cx.spawn(async move |_| chosen(answer.await, buttons))
}
