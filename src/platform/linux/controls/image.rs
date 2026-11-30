//! Images and symbols: symbolic icons from the icon theme tinted like text, or a raster as is.

use gpui::{AnyElement, App, IntoElement, Window, px};

use super::symbol;
use crate::controls::NativeImage;
use crate::controls::image::{Source, Tint};
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::style::palette;

impl ComposedElement for NativeImage {
    fn render(&mut self, _: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let ink = match self.tint {
            Tint::System(color) => p.system_color(color),
            Tint::Fixed(color) => color,
            Tint::Untinted => p.fg,
        };
        match &self.source {
            Source::Named(name) => symbol(name, px(16.), ink, cx),
            Source::Symbol((name, size, _)) => {
                let size = f32::from_bits(*size);
                let side = if size.is_finite() && size > 0. {
                    size.min(512.)
                } else {
                    16.
                };
                symbol(name, px(side), ink, cx)
            }
            Source::Raster(raster) => raster.img().into_any_element(),
        }
    }
}

composed_element!(NativeImage);
