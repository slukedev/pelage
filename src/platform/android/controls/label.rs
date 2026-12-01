//! `native_label` as Compose `Text` in the theme's body style, its colour a scheme role, so it
//! scales with the font size setting and follows dynamic colour. `disabled` is the Material
//! disabled role, `onSurface` at 38%.

use crate::controls::label::{LabelAlign, NativeLabel};
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::colors::ink;
use crate::platform::android::controls::write_ink;
use crate::platform::android::host::Props;

/// Kotlin's `LabelAlign` mirrors these; natural follows the layout direction.
pub(crate) fn align(align: LabelAlign) -> i32 {
    match align {
        LabelAlign::Natural => 0,
        LabelAlign::Left => 1,
        LabelAlign::Center => 2,
        LabelAlign::Right => 3,
    }
}

pub(crate) fn write(label: &NativeLabel, props: &mut Props<'_>) {
    props
        .str(Prop::Title, &label.text)
        .opt(Prop::FontSize, label.font_size.map(f32::from), Props::f32)
        .i32(Prop::FontWeight, label.weight.0.round() as i32)
        .i32(Prop::Align, align(label.align))
        .bool(Prop::Tabular, label.tabular)
        .bool(Prop::Truncates, label.truncates)
        .bool(Prop::Wraps, label.wraps)
        .bool(Prop::Enabled, !label.disabled);
    write_ink(props, ink(label.color));
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window, relative, size};

    use super::*;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::fields;
    use crate::platform::android::host::{NativeHost, Slot, hosted_element, measured};

    impl NativeElement for NativeLabel {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            if self.wraps {
                return Style {
                    size: size(relative(1.).into(), relative(1.).into()),
                    ..Default::default()
                };
            }
            let font = self
                .font_size
                .map(|size| f32::from(size).to_string())
                .unwrap_or_default();
            let weight = (self.weight.0.round() as i32).to_string();
            let tabular = if self.tabular { "1" } else { "0" };
            let text = if self.text.is_empty() {
                "Ag"
            } else {
                &self.text
            };
            measured(
                window,
                Kind::Label,
                &fields(&[text, &font, &weight, tabular]),
                (text.chars().count() as f32 * 8., 20.),
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Label);
            slot.host.props(node, |props| write(self, props));
        }
    }

    hosted_element!(NativeLabel);
}
