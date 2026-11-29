//! `GtkLabel`: the system font, ellipsized or wrapped, with `.numeric`'s tabular figures.

use std::sync::{Arc, LazyLock};

use gpui::{
    AnyElement, App, FontFeatures, IntoElement, ParentElement, Styled, TextAlign, Window, div,
    prelude::FluentBuilder, relative,
};

use super::text_base;
use crate::controls::{LabelAlign, NativeLabel};
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::style::palette;

/// `font-variant-numeric: tabular-nums`, shared so no label allocates it per frame.
pub(crate) static TABULAR: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

impl ComposedElement for NativeLabel {
    fn render(&mut self, _: &mut Window, _: &mut App) -> AnyElement {
        let p = palette();
        let size = self.font_size.unwrap_or(p.font_size);
        let mut color = p.system_color(self.color);
        if self.disabled {
            color = color.opacity(p.alpha.disabled);
        }
        let align = match self.align {
            LabelAlign::Natural | LabelAlign::Left => TextAlign::Left,
            LabelAlign::Center => TextAlign::Center,
            LabelAlign::Right => TextAlign::Right,
        };
        text_base(div(), &p)
            .w_full()
            .min_w_0()
            .text_size(size)
            .line_height(size * 1.2)
            .when(!self.wraps, |this| this.h(size * 1.2))
            .when(self.wraps, |this| this.h(relative(1.)))
            .font_weight(self.weight)
            .text_color(color)
            .text_align(align)
            .when(self.tabular, |this| this.font_features(TABULAR.clone()))
            .when(self.truncates && !self.wraps, |this| this.truncate())
            .when(!self.truncates && !self.wraps, |this| {
                this.whitespace_nowrap()
            })
            .child(self.text.clone())
            .into_any_element()
    }
}

composed_element!(NativeLabel);
