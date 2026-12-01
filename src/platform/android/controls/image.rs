//! `native_symbol` and `native_image` as Material Symbols Rounded glyphs (SF names mapped in
//! [`symbols`](super::symbols)); an image name that is no symbol is the app's drawable resource
//! of that name. `native_raster` needs no Compose node: GPUI draws the decoded bitmap itself, in
//! the same frame as the content around it.

use crate::controls::image::{NativeImage, Source, Tint};
use crate::platform::android::batch::{Prop, argb};
use crate::platform::android::controls::colors::{Ink, ink};
use crate::platform::android::controls::symbols::material_name;
use crate::platform::android::controls::write_ink;
use crate::platform::android::host::Props;

/// The symbol's point size, 24 dp (Material's icon size) for a named image.
pub(crate) fn side(image: &NativeImage) -> f32 {
    match &image.source {
        Source::Symbol((_, size, _)) => f32::from_bits(*size),
        _ => 24.,
    }
}

pub(crate) fn write(image: &NativeImage, props: &mut Props<'_>) {
    let (name, weight) = match &image.source {
        Source::Named(name) => (name.as_str(), None),
        Source::Symbol((name, _, weight)) => (name.as_str(), Some(f32::from_bits(*weight))),
        Source::Raster(_) => return,
    };
    props
        .str(Prop::Symbol, material_name(name))
        .str(Prop::Title, name)
        .f32(Prop::FontSize, side(image))
        .opt(
            Prop::FontWeight,
            weight.map(|weight| weight.round() as i32),
            Props::i32,
        )
        .bool(Prop::Untinted, matches!(image.tint, Tint::Untinted));
    match image.tint {
        Tint::System(color) => write_ink(props, ink(color)),
        Tint::Fixed(color) => write_ink(props, Ink::Fixed(argb(color), argb(color))),
        Tint::Untinted => {
            props
                .opt(Prop::Style, None, Props::i32)
                .opt(Prop::Color, None::<u32>, |p, _, _| p)
                .opt(Prop::Tint, None::<u32>, |p, _, _| p);
        }
    }
}

#[cfg(target_os = "android")]
mod element {
    use gpui::{App, Corners, Style, Window, px, size};

    use super::*;
    use crate::core::element::{NativeElement, snap_origin};
    use crate::platform::android::batch::Kind;
    use crate::platform::android::controls::fields;
    use crate::platform::android::host::{NativeHost, Slot, hosted_element, measured};

    impl NativeElement for NativeImage {
        type Host = NativeHost;

        fn layout(&self, window: &mut Window, _: &mut App) -> Style {
            match &self.source {
                Source::Raster(raster) => Style {
                    size: size(raster.size.width.into(), raster.size.height.into()),
                    ..Default::default()
                },
                Source::Symbol(_) => {
                    let side = side(self);
                    Style {
                        size: size(px(side).into(), px(side).into()),
                        ..Default::default()
                    }
                }
                Source::Named(name) => measured(
                    window,
                    Kind::Symbol,
                    &fields(&[material_name(name), name]),
                    (24., 24.),
                ),
            }
        }

        fn paint(&mut self, mut slot: Slot, window: &mut Window, _: &mut App) {
            snap_origin(&mut slot, window.scale_factor());
            if let Source::Raster(raster) = &self.source {
                let bounds = slot.bounds;
                // A raster that fails to paint leaves its space empty, as a missing image does.
                let _ = window.paint_image(
                    bounds,
                    bounds,
                    Corners::default(),
                    raster.image.clone(),
                    0,
                    false,
                );
                return;
            }
            let node = slot.place::<Self>(Kind::Symbol);
            slot.host.props(node, |props| write(self, props));
        }
    }

    hosted_element!(NativeImage);
}
