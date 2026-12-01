//! `native_checkbox` (Material's `Checkbox`, tri-state when mixed), `native_radio`
//! (`RadioButton`) with the title in one toggleable row, and `native_segmented` as an Expressive
//! connected button group.
//!
//! `control_size` is ignored on all three: Material has one checkbox, radio and segment height.
//! The segmented control's `style` and `selected_bezel_color` are macOS only and ignored; a
//! selected segment uses the group's checked colours. `SelectAny` keeps which segments are on in
//! Kotlin, as AppKit keeps it in the control: the builder holds a single index.

use crate::controls::button::{
    CheckState, NativeCheckbox, NativeRadio, NativeSegmented, TrackingMode,
};
use crate::core::value::NativeValue;
use crate::platform::android::batch::Prop;
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::write_label;
use crate::platform::android::host::Props;

/// `Prop::Checked`: 0 off, 1 on, 2 mixed. Kotlin reports a tap the same way.
pub(crate) fn checked(state: CheckState) -> i32 {
    match state {
        CheckState::Off => 0,
        CheckState::On => 1,
        CheckState::Mixed => 2,
    }
}

/// A reported `Checked` as the value a checkbox handler reads: AppKit's `-1` for mixed.
pub(crate) fn checkbox_value(value: NativeValue) -> NativeValue {
    match value {
        NativeValue::Int(2) => NativeValue::Int(-1),
        value => value,
    }
}

pub(crate) fn write_checkbox(checkbox: &NativeCheckbox, name: Option<&str>, props: &mut Props<'_>) {
    props
        .i32(Prop::Checked, checked(checkbox.state))
        .bool(Prop::AllowsMixed, checkbox.allows_mixed)
        .str(Prop::Title, &checkbox.title)
        .bool(Prop::Enabled, checkbox.enabled);
    write_label(props, name);
}

pub(crate) fn write_radio(radio: &NativeRadio, name: Option<&str>, props: &mut Props<'_>) {
    props
        .bool(Prop::On, radio.selected)
        .str(Prop::Title, &radio.title)
        .bool(Prop::Enabled, radio.enabled);
    write_label(props, name);
}

/// Kotlin's `TrackingMode` mirrors these.
pub(crate) fn tracking(mode: TrackingMode) -> i32 {
    match mode {
        TrackingMode::SelectOne => 0,
        TrackingMode::SelectAny => 1,
        TrackingMode::Momentary => 2,
    }
}

pub(crate) fn segment_symbols(segmented: &NativeSegmented) -> Vec<&str> {
    segmented
        .symbols
        .iter()
        .map(|name| material_name(name))
        .collect()
}

pub(crate) fn write_segmented(
    segmented: &NativeSegmented,
    name: Option<&str>,
    props: &mut Props<'_>,
) {
    let selected = i32::try_from(segmented.selected).unwrap_or(-1);
    props
        .strs(Prop::Items, &segmented.segments)
        .strs(Prop::Symbols, &segment_symbols(segmented))
        .i32(Prop::SelectedIndex, selected)
        .i32(Prop::TrackingMode, tracking(segmented.tracking))
        .bools(Prop::SegmentsEnabled, &segmented.segments_enabled)
        .bool(Prop::Enabled, segmented.enabled);
    write_label(props, name);
}

#[cfg(target_os = "android")]
mod element {
    use std::rc::Rc;

    use gpui::{App, Style, Window};

    use super::*;
    use crate::core::a11y::{accessible_name, titled_name};
    use crate::core::element::{NativeElement, snap_origin};
    use crate::core::value::NativeHandler;
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::fields;
    use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

    /// The 40 dp state layer in a 48 dp touch target, before an activity can answer.
    const BOX: (f32, f32) = (48., 48.);

    impl NativeElement for NativeCheckbox {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::Checkbox, &fields(&[&self.title]), BOX)
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Checkbox);
            let name = titled_name(self.accessible_label.as_ref(), &self.title);
            slot.host
                .props(node, |props| write_checkbox(self, name.as_deref(), props));
            let handler = self.on_change.take().map(|handler| -> NativeHandler {
                Rc::new(move |value, window, cx| handler(checkbox_value(value), window, cx))
            });
            slot.on_change(ValueKind::Int, handler);
        }
    }

    hosted_element!(NativeCheckbox);

    impl NativeElement for NativeRadio {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            measured(window, Kind::Radio, &fields(&[&self.title]), BOX)
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Radio);
            let name = titled_name(self.accessible_label.as_ref(), &self.title);
            slot.host
                .props(node, |props| write_radio(self, name.as_deref(), props));
            slot.on_change(ValueKind::Bool, self.on_change.take());
        }
    }

    hosted_element!(NativeRadio);

    impl NativeElement for NativeSegmented {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            let symbols = segment_symbols(self).join("\u{1e}");
            let segments = self.segments.join("\u{1e}");
            measured(
                window,
                Kind::Segmented,
                &fields(&[&segments, &symbols]),
                (240., 48.),
            )
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Segmented);
            let name = accessible_name(self.accessible_label.as_ref());
            slot.host
                .props(node, |props| write_segmented(self, name.as_deref(), props));
            slot.on_change(ValueKind::Int, self.on_change.take());
        }
    }

    hosted_element!(NativeSegmented);
}
