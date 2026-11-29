use gpui::{ElementId, Hsla};

use crate::core::theme::SystemColor;

pub fn native_rule(id: impl Into<ElementId>) -> NativeRule {
    NativeRule {
        id: id.into(),
        color: SystemColor::Separator,
        tint: None,
        corner_radius: 0.,
    }
}

pub struct NativeRule {
    pub(crate) id: ElementId,
    pub(crate) color: SystemColor,
    pub(crate) tint: Option<Hsla>,
    pub(crate) corner_radius: f64,
}

impl NativeRule {
    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = f64::from(radius);
        self
    }

    pub fn color(mut self, color: SystemColor) -> Self {
        self.color = color;
        self
    }

    pub fn tint(mut self, tint: impl Into<Hsla>) -> Self {
        self.tint = Some(tint.into());
        self
    }
}
