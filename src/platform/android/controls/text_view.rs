//! `native_text_view` as a Material 3 outlined field with multi-line limits: as tall as its
//! `Lines`, scrolling past them. Text travels as a text field's does: Kotlin owns it while the
//! user types and reports each edit with a generation, and the app's text comes back only when
//! it differs, so typing is never clobbered. Return starts a line; there is no IME action.

use crate::controls::NativeTextView;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::rules::control_size;
use crate::platform::android::controls::{fields, write_label};
use crate::platform::android::host::Props;

pub(crate) fn write(view: &NativeTextView, name: Option<&str>, props: &mut Props<'_>) {
    props
        .text(&view.text)
        .str(Prop::Placeholder, &view.placeholder)
        .i32(Prop::Lines, view.lines as i32)
        .bool(Prop::FillWidth, view.stretch)
        .bool(Prop::Editable, view.editable)
        .i32(Prop::ControlSize, control_size(view.control_size))
        .opt(Prop::FontSize, view.font_size, Props::f32)
        .bool(Prop::IsError, view.error)
        .bool(Prop::Enabled, view.enabled);
    write_label(props, name);
}

/// Everything the view's height depends on, for `Metrics`.
pub(crate) fn measure_key(view: &NativeTextView) -> Vec<u8> {
    let size = control_size(view.control_size).to_string();
    let font = view.font_size.map(|f| f.to_string()).unwrap_or_default();
    fields(&[&size, &font, &view.lines.to_string()])
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window, px, relative};

    use super::*;
    use crate::controls::text_view::WIDTH;
    use crate::core::a11y::accessible_name;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    impl NativeElement for NativeTextView {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            // Material's body line is 24 dp, inside 16 dp above and below.
            let fallback = (WIDTH, 24. * self.lines as f32 + 32.);
            let mut style = measured(window, Kind::TextView, &measure_key(self), fallback);
            style.size.width = if self.stretch {
                relative(1.).into()
            } else {
                px(WIDTH).into()
            };
            style
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::TextView);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write(self, name.as_deref(), props));
            slot.on_change(ValueKind::Text, self.on_change.take());
        }
    }

    hosted_element!(NativeTextView);
}
