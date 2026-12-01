//! `native_rule` as Material's divider: horizontal or vertical by its shape, `outlineVariant`
//! unless coloured otherwise, its ends rounded by `corner_radius`.

use crate::controls::rule::NativeRule;
use crate::platform::android::batch::{Prop, argb};
use crate::platform::android::controls::colors::{Ink, ink};
use crate::platform::android::controls::write_ink;
use crate::platform::android::host::Props;

pub(crate) fn write(rule: &NativeRule, props: &mut Props<'_>) {
    let drawn = match rule.tint {
        Some(tint) => Ink::Fixed(argb(tint), argb(tint)),
        None => ink(rule.color),
    };
    write_ink(props, drawn);
    props.f32(Prop::CornerRadius, rule.corner_radius as f32);
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Style, Window};

    use super::*;
    use crate::core::element::{NativeElement, full_size, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::host::{NativeHost, Slot, hosted_element};

    /// Sized by its parent, as on the other platforms.
    impl NativeElement for NativeRule {
        type Host = NativeHost;

        fn layout(&self, _: &mut Window, _: &mut App) -> Style {
            full_size()
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            let node = slot.place::<Self>(Kind::Rule);
            slot.host.props(node, |props| write(self, props));
        }
    }

    hosted_element!(NativeRule);
}
