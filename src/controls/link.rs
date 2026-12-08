use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::{ControlSize, NativeHandler, NativeValue};

/// A text link: a link-style `NSButton` on macOS, a plain `UIButton` in the link colour on iOS,
/// a `HyperlinkButton` on Windows, Adwaita's `.link` button on Linux and a Material text button on
/// Android. A click opens [`NativeLink::url`] through [`open_url`](crate::dialogs::open_url), so
/// only `http`, `https` and `mailto` links open, then runs [`NativeLink::on_click`].
pub fn native_link(id: impl Into<ElementId>, title: impl Into<String>) -> NativeLink {
    NativeLink {
        id: id.into(),
        accessible_label: None,
        title: title.into(),
        url: None,
        control_size: ControlSize::default(),
        enabled: true,
        on_click: None,
    }
}

pub struct NativeLink {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) title: String,
    pub(crate) url: Option<SharedString>,
    pub(crate) control_size: ControlSize,
    pub(crate) enabled: bool,
    pub(crate) on_click: Option<NativeHandler>,
}

impl NativeLink {
    /// The name assistive technology reads for this control, in place of its title. A form
    /// row gives its own title only to a control that has neither.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Opened on click with the user's handler for it. A link the allowlist refuses is logged
    /// and not opened; use [`open_url_allowing`](crate::dialogs::open_url_allowing) from
    /// [`Self::on_click`] for other schemes.
    pub fn url(mut self, url: impl Into<SharedString>) -> Self {
        self.url = Some(url.into());
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Runs after the URL, if any, was handed to the system: in-app links need no URL.
    pub fn on_click(mut self, handler: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(move |_, window, cx| handler(&(), window, cx)));
        self
    }

    /// What a click runs: the URL, then the app's handler. `None` when there is nothing to do.
    pub(crate) fn activation(&mut self) -> Option<NativeHandler> {
        let url = self.url.clone().filter(|url| !url.trim().is_empty());
        let user = self.on_click.take();
        if url.is_none() && user.is_none() {
            return None;
        }
        Some(Rc::new(move |value: NativeValue, window, cx| {
            if let Some(url) = &url {
                open(url, window, cx);
            }
            if let Some(user) = &user {
                user(value, window, cx);
            }
        }))
    }
}

fn open(url: &str, window: &mut Window, cx: &mut App) {
    let opening = crate::dialogs::open_url(window, cx, url);
    cx.spawn(async move |_| {
        // The URL is the app's content: the log names only what went wrong.
        if let Err(error) = opening.await {
            let why = match error {
                crate::dialogs::DialogError::Refused(_) => "its scheme is not allowed",
                crate::dialogs::DialogError::Unavailable(_) => "no handler is available",
                crate::dialogs::DialogError::Failed(_) => "the system could not open it",
            };
            log::warn!("native_link: the link did not open: {why}");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_with_neither_url_nor_handler_does_nothing_on_click() {
        assert!(native_link("l", "Help").activation().is_none());
        assert!(native_link("l", "Help").url("  ").activation().is_none());
    }

    #[test]
    fn a_url_or_a_handler_makes_a_click_do_something() {
        assert!(
            native_link("l", "Help")
                .url("https://example.com")
                .activation()
                .is_some()
        );
        assert!(
            native_link("l", "Help")
                .on_click(|_, _, _| {})
                .activation()
                .is_some()
        );
    }
}
