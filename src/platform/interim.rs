//! GPUI's own prompt, for an alert where the platform's cannot be shown.

use gpui::{App, PromptButton, PromptLevel, Task, Window};

use crate::controls::alert::{Alert, AlertStyle};

pub(crate) fn present_alert(
    alert: Alert,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let level = match alert.style {
        AlertStyle::Informational => PromptLevel::Info,
        AlertStyle::Warning => PromptLevel::Warning,
        AlertStyle::Critical => PromptLevel::Critical,
    };
    let keys = alert.keys();
    let buttons: Vec<PromptButton> = alert
        .resolved_buttons()
        .into_iter()
        .enumerate()
        .map(|(index, (label, _))| {
            if keys.default == Some(index) {
                PromptButton::Ok(label)
            } else if keys.cancel == Some(index) {
                PromptButton::Cancel(label)
            } else {
                PromptButton::Other(label)
            }
        })
        .collect();
    let answer = window.prompt(level, &alert.title, alert.message.as_deref(), &buttons, cx);
    cx.spawn(async move |_| answer.await.ok())
}
