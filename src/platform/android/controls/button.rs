//! `native_button` as a Material 3 Expressive button: filled, tonal, outlined, text or icon,
//! picked by [`button_kind`] from the shared bezel; corners morph on press, and `on` makes it a
//! toggle button.

use crate::controls::button::NativeButton;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::{ButtonKind, button_kind, control_size};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::{fields, write_label};
use crate::platform::android::host::Props;

pub(crate) struct Face<'a> {
    pub kind: ButtonKind,
    /// Drawn; empty for a symbol-only button, whose title names it instead.
    pub title: &'a str,
    pub symbol: Option<&'a str>,
    /// The symbol sits after the title rather than replacing it.
    pub trailing: bool,
}

pub(crate) fn face(button: &NativeButton) -> Face<'_> {
    let symbol = button.symbol.as_deref().map(material_name);
    let icon_only = symbol.is_some() && button.symbol_only;
    let shown = if icon_only { "" } else { button.title.as_str() };
    Face {
        kind: button_kind(
            button.bezel,
            button.default_button,
            !shown.trim().is_empty(),
            symbol.is_some(),
        ),
        title: shown,
        symbol,
        trailing: !button.symbol_only && !button.symbol_leads,
    }
}

/// Everything the button's size depends on, for `Metrics`.
pub(crate) fn measure_key(button: &NativeButton) -> Vec<u8> {
    let face = face(button);
    let kind = (face.kind as i32).to_string();
    let size = control_size(button.control_size).to_string();
    let font = button
        .font_size
        .map(|size| f32::from(size).to_string())
        .unwrap_or_default();
    let weight = button
        .weight
        .map(|weight| weight.0.to_string())
        .unwrap_or_default();
    fields(&[
        &kind,
        face.title,
        face.symbol.unwrap_or(""),
        &size,
        &font,
        &weight,
    ])
}

/// Every builder prop but the macOS-only `border_on_hover`, which nothing on Android shows.
pub(crate) fn write(button: &NativeButton, name: Option<&str>, props: &mut Props<'_>) {
    let face = face(button);
    let (leading, trailing) = match face.symbol {
        Some(symbol) if face.trailing => (None, Some(symbol)),
        symbol => (symbol, None),
    };
    props
        .i32(Prop::ButtonKind, face.kind as i32)
        .str(Prop::Title, &button.title)
        .opt(Prop::Symbol, leading, Props::str)
        .opt(Prop::TrailingSymbol, trailing, Props::str)
        .i32(Prop::ControlSize, control_size(button.control_size))
        .opt(Prop::FontSize, button.font_size.map(f32::from), Props::f32)
        .opt(
            Prop::FontWeight,
            button.weight.map(|weight| weight.0.round() as i32),
            Props::i32,
        )
        .opt(Prop::On, button.on, Props::bool)
        .bool(Prop::IsDefault, button.default_button)
        .opt(Prop::Square, button.square, Props::f32)
        .bool(
            Prop::FillWidth,
            button.width.is_some() || button.square.is_some(),
        )
        .bool(Prop::Enabled, button.enabled);
    write_label(props, name);
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window, px, size};

    use super::*;
    use crate::controls::with_width;
    use crate::core::a11y::titled_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    /// Before an activity can answer: a regular tonal button's height in the touch target.
    const FALLBACK: (f32, f32) = (96., 48.);

    impl NativeElement for NativeButton {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            if let Some(side) = self.square {
                let side = side.max(48.);
                return Style {
                    size: size(px(side).into(), px(side).into()),
                    ..Default::default()
                };
            }
            with_width(
                measured(window, Kind::Button, &measure_key(self), FALLBACK),
                self.width,
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Button);
            let name = titled_name(self.accessible_label.as_ref(), face(self).title);
            slot.host
                .props(node, |props| write(self, name.as_deref(), props));
            slot.on_change(ValueKind::None, self.on_click.take());
        }
    }

    hosted_element!(NativeButton);
}
