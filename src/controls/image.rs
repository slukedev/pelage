use gpui::{ElementId, FontWeight, Hsla};

use crate::core::theme::SystemColor;
use crate::core::value::Symbol;

pub(crate) type SymbolKey = (String, u32, u32);

pub fn native_image(id: impl Into<ElementId>, name: &str) -> NativeImage {
    sourced(id, Source::Named(name.to_string()))
}

pub fn native_symbol(
    id: impl Into<ElementId>,
    name: &str,
    size: f32,
    weight: FontWeight,
) -> NativeImage {
    sourced(
        id,
        Source::Symbol((name.to_string(), size.to_bits(), weight.0.to_bits())),
    )
}

pub fn native_raster(id: impl Into<ElementId>, raster: Symbol) -> NativeImage {
    sourced(id, Source::Raster(raster))
}

pub(crate) fn sourced(id: impl Into<ElementId>, source: Source) -> NativeImage {
    NativeImage {
        id: id.into(),
        source,
        tint: Tint::System(SystemColor::Label),
    }
}

pub(crate) enum Source {
    Named(String),
    Symbol(SymbolKey),
    Raster(Symbol),
}

#[derive(Clone, Copy)]
pub(crate) enum Tint {
    System(SystemColor),
    Fixed(Hsla),
    Untinted,
}

pub struct NativeImage {
    pub(crate) id: ElementId,
    pub(crate) source: Source,
    pub(crate) tint: Tint,
}

impl NativeImage {
    pub fn tint(mut self, tint: SystemColor) -> Self {
        self.tint = Tint::System(tint);
        self
    }

    pub fn ink(mut self, ink: impl Into<Hsla>) -> Self {
        self.tint = Tint::Fixed(ink.into());
        self
    }

    /// AppKit inks the template itself, fading it while the window is not key.
    pub fn untinted(mut self) -> Self {
        self.tint = Tint::Untinted;
        self
    }
}
