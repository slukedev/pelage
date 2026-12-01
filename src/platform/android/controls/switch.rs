//! `native_switch` as Material 3's `Switch`, the check icon in its thumb when on.

use gpui::{App, Style, Window};

use crate::controls::switch::NativeSwitch;
use crate::core::element::{NativeElement, snap_origin};
use crate::platform::android::batch::{Kind, Prop};
use crate::platform::android::host::{NativeHost, Slot, ValueKind, hosted_element, measured};

/// M3's switch is 52 x 32 dp in a 48 dp touch target; Kotlin's `Metrics` is the source, this
/// only stands in before an activity can answer.
const FALLBACK: (f32, f32) = (52., 48.);

/// Compose draws one switch size; `control_size` is ignored.
impl NativeElement for NativeSwitch {
    type Host = NativeHost;

    fn layout(&self, window: &mut Window, _: &mut App) -> Style {
        measured(window, Kind::Switch, &[], FALLBACK)
    }

    fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
        snap_origin(&mut slot, window.scale_factor());
        let node = slot.place::<Self>(Kind::Switch);
        slot.host.props(node, |props| {
            props
                .bool(Prop::On, self.on)
                .bool(Prop::Enabled, self.enabled)
                .opt(
                    Prop::AccessibilityLabel,
                    self.accessible_label.as_deref(),
                    |props, prop, label| props.str(prop, label),
                );
        });
        slot.on_change(ValueKind::Bool, self.on_change.take());
    }
}

hosted_element!(NativeSwitch);
