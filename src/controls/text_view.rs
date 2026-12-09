use std::borrow::Cow;

use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::{ControlSize, NativeHandler, text_handler};

/// Visible lines when the app names none: room for a short note without crowding a form.
const DEFAULT_LINES: u32 = 4;
/// More visible lines than this is a document, which wants its own scroll view.
pub(crate) const MAX_LINES: u32 = 40;
/// The width of a text view that does not [`stretch`](NativeTextView::stretch).
pub(crate) const WIDTH: f32 = 280.;

/// Multi-line, wrapping, scrolling text: an `NSTextView` in an `NSScrollView` on macOS, a
/// `UITextView` on iOS, a `TextBox` that accepts Return on Windows, a composed `GtkTextView` with
/// Adwaita's entry look on Linux and a multi-line outlined text field on Android. Return starts a
/// new line; there is no submit.
///
/// `text` must be the state `on_change` writes, as for [`native_text_field`](crate::native_text_field).
pub fn native_text_view(id: impl Into<ElementId>, text: &str) -> NativeTextView {
    NativeTextView {
        id: id.into(),
        accessible_label: None,
        text: SharedString::from(text.to_owned()),
        placeholder: SharedString::default(),
        lines: DEFAULT_LINES,
        stretch: false,
        editable: true,
        enabled: true,
        error: false,
        control_size: ControlSize::default(),
        font_size: None,
        on_change: None,
    }
}

pub struct NativeTextView {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) text: SharedString,
    pub(crate) placeholder: SharedString,
    pub(crate) lines: u32,
    pub(crate) stretch: bool,
    pub(crate) editable: bool,
    pub(crate) enabled: bool,
    pub(crate) error: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) font_size: Option<f32>,
    pub(crate) on_change: Option<NativeHandler>,
}

impl NativeTextView {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Shown while the text is empty, in the platform's placeholder colour.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// How many lines of text show before the view scrolls, 1 to 40; 4 by default. The height
    /// follows the font, so it grows with the user's text size.
    pub fn lines(mut self, lines: u32) -> Self {
        self.lines = lines.clamp(1, MAX_LINES);
        self
    }

    /// Fills the width offered, rather than 280 points.
    pub fn stretch(mut self) -> Self {
        self.stretch = true;
        self
    }

    /// Off: the text can be selected and copied but not changed. On by default.
    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Marks the text as wrong. Linux: Adwaita's `.error` style. Android: Material's error
    /// colours. Ignored on macOS, iOS and Windows, where the app says what is wrong beside it.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    /// The system font at this point size, in place of the control size's own.
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Every edit, with the whole text.
    pub fn on_change(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(text_handler(handler));
        self
    }

    /// Whether the user may change the text now.
    pub(crate) fn writable(&self) -> bool {
        self.enabled && self.editable
    }
}

/// `text` with Windows' and classic Mac line breaks made `\n`, as every other platform reports
/// them: WinUI's text box keeps a lone `\r` for each.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn unix_lines(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_lines_stay_between_one_and_the_maximum() {
        assert_eq!(native_text_view("t", "").lines(0).lines, 1);
        assert_eq!(native_text_view("t", "").lines(1000).lines, MAX_LINES);
        assert_eq!(native_text_view("t", "").lines, DEFAULT_LINES);
    }

    #[test]
    fn a_disabled_or_read_only_view_takes_no_typing() {
        assert!(native_text_view("t", "").writable());
        assert!(!native_text_view("t", "").editable(false).writable());
        assert!(!native_text_view("t", "").enabled(false).writable());
    }

    #[test]
    fn every_line_break_reads_as_a_newline() {
        assert_eq!(unix_lines("a\rb\r\nc\nd"), "a\nb\nc\nd");
        assert!(matches!(unix_lines("plain\ntext"), Cow::Borrowed(_)));
    }
}
