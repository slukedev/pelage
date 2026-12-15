//! `native_text_field`, `native_secure_field`, `native_search_field` and `native_combo_box` as
//! Material 3 outlined fields on Compose's state-based `TextFieldState`: Kotlin owns the text
//! while the user types and reports each edit with a generation; Rust sends the app's text back
//! only when it differs, tagged with the last generation it saw, so typing is never clobbered.
//!
//! The IME action follows the field: Search for a search field, Next when focus moves on to
//! another hosted field, else Done; any of them submits. A secure field hides its text, offers
//! no copy or cut, and asks the keyboard not to learn from it. A combo box is an exposed
//! dropdown menu on an editable field. `control_size` and `font_size` set the text size.

use std::rc::Rc;

use crate::controls::label::LabelAlign;
use crate::controls::text_field::{Kind as FieldKind, NativeTextField};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::controls::label::align as label_align;
use crate::platform::android::controls::rules::{control_size, utf16_range};
use crate::platform::android::controls::write_label;
use crate::platform::android::host::{EventPayload, NativeEvent, NativeRead, Props};

/// Event channels besides 0, the edit.
pub(crate) const SUBMIT: u16 = 1;
pub(crate) const CANCEL: u16 = 2;
pub(crate) const COMMAND: u16 = 3;

pub(crate) fn kind(field: &NativeTextField) -> Kind {
    match field.kind {
        FieldKind::Plain => Kind::TextField,
        FieldKind::Secure => Kind::SecureField,
        FieldKind::Search => Kind::SearchField,
        FieldKind::Combo => Kind::ComboBox,
    }
}

pub(crate) fn write(field: &NativeTextField, name: Option<&str>, props: &mut Props<'_>) {
    let selection = field
        .editing
        .as_ref()
        .map(|range| utf16_range(&field.text, range));
    props
        .text(&field.text)
        .str(Prop::Placeholder, &field.placeholder)
        .strs(Prop::Items, &field.items)
        .bool(Prop::FillWidth, field.stretch)
        .bool(Prop::Borderless, field.borderless)
        .i32(Prop::ControlSize, control_size(field.control_size))
        .opt(Prop::FontSize, field.font_size, Props::f32)
        .opt(
            Prop::FontWeight,
            field.weight.map(|weight| weight.0.round() as i32),
            Props::i32,
        )
        .opt(
            Prop::Align,
            (field.align != LabelAlign::Natural).then(|| label_align(field.align)),
            Props::i32,
        )
        .opt(Prop::Tabular, field.tabular.then_some(true), Props::bool)
        .opt(Prop::Selection, selection, |props, prop, (start, end)| {
            props.i32_range(prop, start, end)
        })
        .bool(Prop::IsError, field.error)
        .strs(Prop::Commands, field.commands)
        .bool(Prop::Enabled, field.enabled);
    write_label(props, name);
}

/// A command event's name and the field's text, as `on_command` takes them: Kotlin sends both
/// as one string, split at the first newline (command names have none).
pub(crate) fn command_read() -> NativeRead {
    Rc::new(|event: &NativeEvent| match &event.payload {
        EventPayload::Command(both) => {
            let (name, text) = both.split_once('\n').unwrap_or((both, ""));
            Box::new((name.to_owned(), text.to_owned()))
        }
        _ => Box::new(()),
    })
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window, px, relative};

    use super::*;
    use crate::core::a11y::accessible_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::controls::fields;
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    impl NativeElement for NativeTextField {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let size = control_size(self.control_size).to_string();
            let font = self.font_size.map(|f| f.to_string()).unwrap_or_default();
            let borderless = if self.borderless { "1" } else { "0" };
            let mut style = measured(
                window,
                kind(self),
                &fields(&[&size, &font, borderless]),
                (280., 56.),
            );
            if self.stretch {
                style.size.width = relative(1.).into();
            } else {
                style.size.width = px(280.).into();
            }
            style
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = match kind(self) {
                Kind::SecureField => slot.place::<(Self, ())>(Kind::SecureField),
                Kind::SearchField => slot.place::<(Self, u8)>(Kind::SearchField),
                Kind::ComboBox => slot.place::<(Self, u16)>(Kind::ComboBox),
                _ => slot.place::<Self>(Kind::TextField),
            };
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write(self, name.as_deref(), props));
            let key = slot.key;
            slot.host
                .on_change(key, ValueKind::Text, self.on_change.take());
            slot.host.on_change_channel(
                key,
                key ^ u64::from(SUBMIT),
                ValueKind::Text,
                self.on_submit.take(),
            );
            slot.host.on_change_channel(
                key,
                key ^ u64::from(CANCEL),
                ValueKind::Text,
                self.on_cancel.take(),
            );
            slot.host.on_event_channel(
                key,
                key ^ u64::from(COMMAND),
                command_read(),
                self.on_command.take(),
            );
        }
    }

    hosted_element!(NativeTextField);
}
