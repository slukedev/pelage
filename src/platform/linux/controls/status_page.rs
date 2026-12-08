//! `AdwStatusPage`: a dimmed symbolic icon, the title, the description and the action, centered
//! in an `AdwClamp` inside a scrolled window, so a short view scrolls rather than clips.

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};

use super::action::{Face, TextButton, text_button};
use super::button::Look;
use super::{keyed, symbol, text_base};
use crate::controls::NativeStatusPage;
use crate::core::element::{ComposedElement, composed_element};
use crate::platform::linux::feedback::clamp_width;
use crate::platform::linux::popover;
use crate::platform::linux::style::palette;
use crate::platform::linux::tokens::adwaita::typography as ty;

/// `_misc.scss` `statuspage`: margins, the spacing around the clamp and inside it, and the
/// icon, for the regular and the `.compact` page.
struct Metrics {
    margin_y: f32,
    spacing: f32,
    icon: f32,
    icon_margin: f32,
    title: ty::TextStyle,
}

const REGULAR: Metrics = Metrics {
    margin_y: 36.,
    spacing: 36.,
    icon: 128.,
    icon_margin: 24.,
    title: ty::TITLE_1,
};

const COMPACT: Metrics = Metrics {
    margin_y: 24.,
    spacing: 24.,
    icon: 96.,
    icon_margin: 12.,
    title: ty::TITLE_2,
};

const MARGIN_X: f32 = 12.;
const CONTENT_SPACING: f32 = 12.;

impl ComposedElement for NativeStatusPage {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let metrics = if self.compact { &COMPACT } else { &REGULAR };
        let measured = keyed(window, cx, |_| px(0.));
        let available = f32::from(*measured.read(cx)) - 2. * MARGIN_X;
        let icon = self.symbol.as_deref().map(|name| {
            div().flex_none().mb(px(metrics.icon_margin)).child(symbol(
                name,
                px(metrics.icon),
                p.dim(),
                cx,
            ))
        });
        let title_size = p.font_size * metrics.title.scale;
        let title = div()
            .w_full()
            .text_center()
            .text_size(title_size)
            .line_height(relative(1.2))
            .font_weight(FontWeight(metrics.title.weight.into()))
            .child(self.title.clone());
        let description = self.description.clone().map(|text| {
            div()
                .w_full()
                .text_center()
                .line_height(relative(ty::BODY.line_height.unwrap_or(1.4)))
                .child(text)
        });
        let action = self.action.clone().map(|label| {
            text_button(
                TextButton {
                    id: (self.id.clone(), "action").into(),
                    label,
                    face: Face::Pill,
                    look: Look::Suggested,
                    handler: self.on_action.clone(),
                },
                &p,
                window,
                cx,
            )
        });

        let clamp = div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(CONTENT_SPACING))
            .map(|this| {
                if available > 0. {
                    this.w(px(clamp_width(available)))
                } else {
                    this.w_full().max_w(px(600.))
                }
            })
            .children(icon)
            .child(title)
            .children(description);

        let store = measured.clone();
        text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::Group)
            .aria_label(self.title.clone())
            .relative()
            .size_full()
            .overflow_y_scroll()
            .text_color(p.fg)
            .child(popover::track_bounds(move |bounds, window, cx| {
                let width: Pixels = bounds.size.width;
                if *store.read(cx) != width {
                    store.update(cx, |stored, _| *stored = width);
                    window.refresh();
                }
            }))
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .px(px(MARGIN_X))
                    .py(px(metrics.margin_y))
                    .gap(px(metrics.spacing))
                    .child(clamp)
                    .when_some(action, |this, action| this.child(action)),
            )
            .into_any_element()
    }
}

composed_element!(NativeStatusPage);
