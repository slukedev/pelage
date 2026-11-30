use std::any::Any;
use std::rc::Rc;

use gpui::{App, ElementId, SharedString, Window};

use crate::core::value::{ControlSize, NativeDispatch, NativeHandler, text_handler};

/// `text` must be the state `on_change` writes; edit chords need `install_menus` on macOS.
pub fn native_text_field(id: impl Into<ElementId>, text: &str) -> NativeTextField {
    NativeTextField::new(id.into(), Kind::Plain, text)
}

pub fn native_secure_field(id: impl Into<ElementId>, text: &str) -> NativeTextField {
    NativeTextField::new(id.into(), Kind::Secure, text)
}

pub fn native_search_field(id: impl Into<ElementId>, text: &str) -> NativeTextField {
    NativeTextField::new(id.into(), Kind::Search, text)
}

/// A field with a pop-up list of [`NativeTextField::items`]; picking one fires `on_change`.
pub fn native_combo_box(id: impl Into<ElementId>, text: &str) -> NativeTextField {
    NativeTextField::new(id.into(), Kind::Combo, text)
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Plain,
    Secure,
    Search,
    Combo,
}

pub struct NativeTextField {
    pub(crate) id: ElementId,
    pub(crate) accessible_label: Option<SharedString>,
    pub(crate) kind: Kind,
    pub(crate) text: SharedString,
    pub(crate) placeholder: SharedString,
    pub(crate) items: Vec<SharedString>,
    pub(crate) enabled: bool,
    pub(crate) stretch: bool,
    pub(crate) borderless: bool,
    pub(crate) control_size: ControlSize,
    pub(crate) font_size: Option<f32>,
    pub(crate) editing: Option<std::ops::Range<usize>>,
    pub(crate) on_change: Option<NativeHandler>,
    pub(crate) on_submit: Option<NativeHandler>,
    pub(crate) on_cancel: Option<NativeHandler>,
    pub(crate) commands: &'static [&'static str],
    pub(crate) on_command: Option<NativeDispatch>,
    /// Off inside a row that draws the ring for it, as `AdwEntryRow` does.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) focus_ring: bool,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) error: bool,
}

impl NativeTextField {
    /// The name assistive technology reads for this control. A form row gives its title to a
    /// control without one; an icon-only control needs one.
    pub fn accessible_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub(crate) fn new(id: ElementId, kind: Kind, text: &str) -> Self {
        Self {
            id,
            accessible_label: None,
            kind,
            text: SharedString::from(text.to_owned()),
            placeholder: SharedString::default(),
            items: Vec::new(),
            control_size: ControlSize::default(),
            font_size: None,
            enabled: true,
            stretch: false,
            borderless: false,
            editing: None,
            on_change: None,
            on_submit: None,
            on_cancel: None,
            commands: &[],
            on_command: None,
            focus_ring: true,
            error: false,
        }
    }
}

impl NativeTextField {
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// A combo box's list.
    pub fn items(mut self, items: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.items = items.into_iter().map(Into::into).collect();
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(text_handler(handler));
        self
    }

    /// Return. A search field's cancel button clears the text and fires both handlers with `""`.
    pub fn on_submit(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(text_handler(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&String, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(text_handler(handler));
        self
    }

    /// `moveRight:` is only taken with the caret at the end of the text.
    pub fn on_command(
        mut self,
        commands: &'static [&'static str],
        handler: impl Fn(&str, &String, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.commands = commands;
        self.on_command = Some(Rc::new(move |value: Box<dyn Any>, window, cx| {
            if let Ok(value) = value.downcast::<(String, String)>() {
                let (command, text) = *value;
                handler(&command, &text, window, cx);
            }
        }));
        self
    }

    pub fn stretch(mut self) -> Self {
        self.stretch = true;
        self
    }

    /// Marks the text as wrong, such as a link that cannot open. Linux: Adwaita's `.error`
    /// style, the text and focus ring in the error colour. Ignored on macOS and Windows, where
    /// the app says what is wrong beside the field.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn borderless(mut self) -> Self {
        self.borderless = true;
        self
    }

    /// Takes first responder on appearing, with these characters selected.
    pub fn editing(mut self, selected: std::ops::Range<usize>) -> Self {
        self.editing = Some(selected);
        self
    }

    pub fn control_size(mut self, control_size: ControlSize) -> Self {
        self.control_size = control_size;
        self
    }

    /// The system font at this point size, in place of the control size's own; the height follows.
    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }
}
