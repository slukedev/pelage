//! The shared builders realized as Compose nodes. Each control: a [`Kind`], a `layout` that asks
//! Kotlin's `Metrics` for its size, and a `paint` that places its node, writes changed props and
//! routes its events.
//!
//! What each control writes is a plain function of its builder, compiled for host tests too, so
//! prop writing and event routing are tested without a device; the `NativeElement` impls are
//! Android's alone.
//!
//! [`Kind`]: crate::platform::android::batch::Kind

#![cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]

mod button;
pub(crate) mod colors;
mod components;
mod image;
mod label;
mod popup;
mod progress;
mod rule;
pub(crate) mod rules;
mod slider;
mod small;
#[cfg(target_os = "android")]
mod switch;
pub(crate) mod symbols;
mod tabs;
#[cfg(test)]
mod tests;
mod text_field;
mod text_view;
mod toggles;

use gpui::{Length, Style, relative};

use crate::platform::android::batch::Prop;
use crate::platform::android::host::Props;
use colors::Ink;

/// What Kotlin's `Metrics` measures with: UTF-8 fields joined by U+001F, which no title holds.
pub(crate) fn fields(parts: &[&str]) -> Vec<u8> {
    parts.join("\u{1f}").into_bytes()
}

/// A Kotlin-measured style whose width is `width` when given, else the whole width offered.
pub(crate) fn filling(mut style: Style, width: Option<Length>) -> Style {
    style.size.width = width.unwrap_or_else(|| relative(1.).into());
    style
}

/// A colour as Kotlin resolves it: a scheme role (`Style`), or a fixed light and dark pair
/// (`Color`, `Tint`). The other form is reset.
pub(crate) fn write_ink(props: &mut Props<'_>, ink: Ink) {
    match ink {
        Ink::Role(..) => {
            props
                .opt(Prop::Style, ink.style(), Props::i32)
                .opt(Prop::Color, None::<u32>, |p, _, _| p)
                .opt(Prop::Tint, None::<u32>, |p, _, _| p);
        }
        Ink::Fixed(light, dark) => {
            props
                .opt(Prop::Style, None, Props::i32)
                .argb(Prop::Color, light)
                .argb(Prop::Tint, dark);
        }
    }
}

/// The accessibility name every control writes: its own, else its form row's title.
pub(crate) fn write_label(props: &mut Props<'_>, name: Option<&str>) {
    props.opt(Prop::AccessibilityLabel, name, Props::str);
}
