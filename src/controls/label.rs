use gpui::{ElementId, FontWeight, Pixels, SharedString};

use crate::core::theme::SystemColor;

pub fn native_label(id: impl Into<ElementId>, text: &str) -> NativeLabel {
    NativeLabel {
        id: id.into(),
        text: SharedString::from(text.to_owned()),
        font_size: None,
        weight: FontWeight::NORMAL,
        color: SystemColor::Label,
        disabled: false,
        align: LabelAlign::default(),
        tabular: false,
        truncates: true,
        wraps: false,
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum LabelAlign {
    #[default]
    Natural,
    Left,
    Center,
    Right,
}

pub struct NativeLabel {
    pub(crate) id: ElementId,
    pub(crate) text: SharedString,
    pub(crate) font_size: Option<Pixels>,
    pub(crate) weight: FontWeight,
    pub(crate) color: SystemColor,
    pub(crate) disabled: bool,
    pub(crate) align: LabelAlign,
    pub(crate) tabular: bool,
    pub(crate) truncates: bool,
    pub(crate) wraps: bool,
}

impl NativeLabel {
    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = Some(font_size);
        self
    }

    pub fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn color(mut self, color: SystemColor) -> Self {
        self.color = color;
        self
    }

    /// Draws its colour with AppKit's disabled effect.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn align(mut self, align: LabelAlign) -> Self {
        self.align = align;
        self
    }

    pub fn tabular(mut self, tabular: bool) -> Self {
        self.tabular = tabular;
        self
    }

    pub fn truncates(mut self, truncates: bool) -> Self {
        self.truncates = truncates;
        self
    }

    /// Wraps by word and takes its parent's height; the caller sizes it to its lines.
    pub fn wraps(mut self, wraps: bool) -> Self {
        self.wraps = wraps;
        self
    }
}
